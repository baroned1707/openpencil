//! Keep the bytes a save is about to replace, so an overwrite is never final.
//!
//! Every `.op` writer ends in an atomic rename over the destination. When the
//! destination already exists, its old bytes would be gone for good: a stale
//! tab, a second instance or a `git checkout` that the editor never noticed can
//! all lead to that. Just before the rename the previous bytes are copied into
//! `<settings dir>/history/<hash of the canonical path>/<UTC time>-<size>.op`
//! (never inside the user's project, so no repository pollution), with a small
//! `meta.json` naming the original path and one `<version>.json` naming who
//! replaced it.
//!
//! A backup is best effort: [`backup_before_replace`] logs a failure and
//! returns, it never blocks the user's save. Retention is bounded per file
//! (newest 20) and across all files (512 MiB, oldest first); the newest
//! version of a file is never pruned, and neither is the OLDEST version this
//! process created for it (the file as it was before the session began).
//! Everything is created owner-only (0600 / 0700) and nothing is read or
//! written through a symlink.
//!
//! A script that saves twenty times in seven seconds must not push every older
//! version out: an automatic writer (headless, MCP, autosave) that replaces
//! bytes it wrote itself a moment ago, for the same kind of writer, keeps the
//! first version of the burst and skips the rest ([`BackupOutcome::SkippedCoalesced`]).
//! "Bytes it wrote itself" is checked against the fingerprint this process left
//! at its last replace: anything else on disk is somebody else's version and is
//! always kept. A user's Cmd+S / Save As is never coalesced.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

/// Versions kept per file.
pub const DEFAULT_MAX_VERSIONS: usize = 20;
/// Bytes kept across every file's versions.
pub const DEFAULT_MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// A file larger than this is not backed up (the log says so).
pub const DEFAULT_MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// A burst of automatic writes within this long of the version that started it
/// adds no further version.
pub const COALESCE_WINDOW_MILLIS: u64 = 60_000;

/// Retention and size limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_versions: usize,
    pub max_total_bytes: u64,
    pub max_file_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_versions: DEFAULT_MAX_VERSIONS,
            max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
        }
    }
}

/// Which save replaced the file; recorded in the version's sidecar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrittenBy {
    CmdS,
    SaveAs,
    Autosave,
    Mcp,
    Headless,
    /// Any other `.op` writer (import publish, legacy upgrade, a CLI).
    Other,
}

impl WrittenBy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CmdS => "cmd-s",
            Self::SaveAs => "save-as",
            Self::Autosave => "autosave",
            Self::Mcp => "mcp",
            Self::Headless => "headless",
            Self::Other => "other",
        }
    }
}

/// What [`backup_existing`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupOutcome {
    /// The old bytes are now this version file.
    Created(PathBuf),
    /// The destination does not exist yet: nothing to keep.
    SkippedMissing,
    /// The newest version already holds exactly these bytes.
    SkippedIdentical,
    /// The destination is above the size limit.
    SkippedTooLarge { bytes: u64 },
    /// A symlink or other non-regular entry: nothing is read through it. A
    /// rename over a symlink replaces the link, not the file it points to.
    SkippedNotRegular,
    /// The bytes are this process's own previous write from the same kind of
    /// automatic writer, less than a minute after the version that began the
    /// burst: that version is kept, this intermediate one is not.
    SkippedCoalesced,
}

/// Why a backup could not be made.
#[derive(Debug)]
pub enum BackupError {
    Io {
        step: &'static str,
        source: io::Error,
    },
    /// A history directory is a symlink or not a directory.
    UnsafeDirectory(PathBuf),
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { step, source } => write!(f, "{step}: {source}"),
            Self::UnsafeDirectory(path) => write!(
                f,
                "{} is not a plain directory; refusing to use it",
                path.display()
            ),
        }
    }
}

impl std::error::Error for BackupError {}

fn io_step(step: &'static str) -> impl FnOnce(io::Error) -> BackupError {
    move |source| BackupError::Io { step, source }
}

/// Serializes backup + prune, so two saves never prune under each other.
pub(super) static STORE_LOCK: Mutex<()> = Mutex::new(());

/// The folder holding every file's versions, inside `settings_dir`.
pub fn history_root(settings_dir: &Path) -> PathBuf {
    settings_dir.join("history")
}

/// Stable identity of a document path: the canonical path when it exists, else
/// the canonical parent plus the file name, else the path as given.
fn canonical_identity(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => {
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            std::fs::canonicalize(parent).map_or_else(|_| path.to_path_buf(), |dir| dir.join(name))
        }
        _ => path.to_path_buf(),
    }
}

/// The folder that holds the versions of `document` under `history_root`
/// (SHA-256 of the canonical path, first 32 hex digits: stable across builds).
pub fn versions_dir_in(history_root: &Path, document: &Path) -> PathBuf {
    let identity = canonical_identity(document);
    let digest = Sha256::digest(identity.to_string_lossy().as_bytes());
    let name: String = digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    history_root.join(name)
}

/// [`versions_dir_in`] for the user's settings directory.
pub fn versions_dir_for_document(document: &Path) -> Option<PathBuf> {
    let settings = crate::settings_io::settings_dir()?;
    Some(versions_dir_in(&history_root(&settings), document))
}

/// Create `dir` (one level) owner-only, or accept an existing real directory.
pub(super) fn ensure_private_dir(dir: &Path) -> Result<(), BackupError> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_dir() => Ok(()),
        Ok(_) => Err(BackupError::UnsafeDirectory(dir.to_path_buf())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = dir.parent() {
                std::fs::create_dir_all(parent).map_err(io_step("create history parent"))?;
            }
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            match builder.create(dir) {
                Ok(()) => Ok(()),
                // Lost a race with another process: fine if it is a real dir.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    match std::fs::symlink_metadata(dir) {
                        Ok(meta) if meta.file_type().is_dir() => Ok(()),
                        _ => Err(BackupError::UnsafeDirectory(dir.to_path_buf())),
                    }
                }
                Err(error) => Err(BackupError::Io {
                    step: "create history directory",
                    source: error,
                }),
            }
        }
        Err(error) => Err(BackupError::Io {
            step: "inspect history directory",
            source: error,
        }),
    }
}

pub(super) fn create_private_file(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// `YYYYMMDDTHHMMSSmmmZ` for `unix_millis` (UTC), so names sort by time.
pub(super) fn utc_stamp(unix_millis: u128) -> String {
    let millis = (unix_millis % 1000) as u32;
    let total_seconds = (unix_millis / 1000) as i64;
    let days = total_seconds.div_euclid(86_400);
    let seconds_of_day = total_seconds.rem_euclid(86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}{millis:03}Z",
        seconds_of_day / 3600,
        seconds_of_day % 3600 / 60,
        seconds_of_day % 60
    )
}

/// One stored version.
#[derive(Debug, Clone)]
struct Version {
    name: String,
    bytes: u64,
}

fn is_version_name(name: &str) -> bool {
    !name.starts_with('.') && name.ends_with(".op")
}

fn sidecar_of(version_path: &Path) -> PathBuf {
    version_path.with_extension("json")
}

/// The versions in `dir`, oldest first (names sort by time).
fn list_versions(dir: &Path) -> Vec<Version> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut versions: Vec<Version> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = entry.metadata().ok()?;
            (is_version_name(&name) && meta.is_file()).then_some(Version {
                name,
                bytes: meta.len(),
            })
        })
        .collect();
    versions.sort_by(|a, b| a.name.cmp(&b.name));
    versions
}

fn same_bytes(left: &Path, right: &Path) -> io::Result<bool> {
    let mut left = std::fs::File::open(left)?;
    let mut right = std::fs::File::open(right)?;
    if left.metadata()?.len() != right.metadata()?.len() {
        return Ok(false);
    }
    let mut left_buffer = vec![0u8; 64 * 1024];
    let mut right_buffer = vec![0u8; 64 * 1024];
    loop {
        let read = left.read(&mut left_buffer)?;
        if read == 0 {
            return Ok(true);
        }
        right.read_exact(&mut right_buffer[..read])?;
        if left_buffer[..read] != right_buffer[..read] {
            return Ok(false);
        }
    }
}

fn write_text_file(path: &Path, text: &str) -> io::Result<()> {
    let mut file = create_private_file(path)?;
    file.write_all(text.as_bytes())
}

fn replace_text_file(path: &Path, text: &str) -> io::Result<()> {
    let temporary = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&temporary);
    write_text_file(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

/// Keep the current bytes of `destination` as a new version under
/// `history_root`, unless there is nothing to keep (see [`BackupOutcome`]).
/// Prunes afterwards. The caller treats an `Err` as "log and carry on".
pub fn backup_existing(
    history_root: &Path,
    destination: &Path,
    written_by: WrittenBy,
    limits: &Limits,
) -> Result<BackupOutcome, BackupError> {
    let _guard = STORE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let metadata = match std::fs::symlink_metadata(destination) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(BackupOutcome::SkippedMissing)
        }
        Err(error) => return Err(io_step("inspect destination")(error)),
    };
    if !metadata.file_type().is_file() {
        return Ok(BackupOutcome::SkippedNotRegular);
    }
    if metadata.len() > limits.max_file_bytes {
        return Ok(BackupOutcome::SkippedTooLarge {
            bytes: metadata.len(),
        });
    }
    ensure_private_dir(history_root)?;
    let dir = versions_dir_in(history_root, destination);
    ensure_private_dir(&dir)?;

    let existing = list_versions(&dir);
    if let Some(newest) = existing.last() {
        if same_bytes(&dir.join(&newest.name), destination).unwrap_or(false) {
            return Ok(BackupOutcome::SkippedIdentical);
        }
    }
    let now_millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    if let Some(newest) = existing.last() {
        let burst = read_burst_start(&sidecar_of(&dir.join(&newest.name)));
        if may_coalesce(
            written_by,
            burst.as_ref(),
            now_millis,
            is_own_last_write(destination),
        ) {
            return Ok(BackupOutcome::SkippedCoalesced);
        }
    }

    let source = std::fs::File::open(destination).map_err(io_step("open destination"))?;
    let temporary = dir.join(format!(".incoming-{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    let copied = (|| -> io::Result<u64> {
        let mut target = create_private_file(&temporary)?;
        let bytes = io::copy(&mut io::BufReader::new(source), &mut target)?;
        target.sync_all()?;
        Ok(bytes)
    })();
    let bytes = match copied {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            return Err(io_step("copy previous bytes")(error));
        }
    };

    // Names sort by time, so a new version must sort after the newest one. A
    // stamp that only avoids an *existing* name is not enough: pruning frees
    // names, and a burst inside one millisecond could then reuse an older
    // slot and be ordered (and pruned) as if it were older.
    let newest_stamp = existing
        .last()
        .and_then(|newest| newest.name.split('-').next())
        .map(str::to_owned);
    let mut offset = 0u128;
    let final_path = loop {
        let stamp = utc_stamp(now_millis + offset);
        if newest_stamp
            .as_deref()
            .is_some_and(|newest| stamp.as_str() <= newest)
        {
            offset += 1;
            continue;
        }
        let name = format!("{stamp}-{bytes}.op");
        let candidate = dir.join(name);
        if std::fs::symlink_metadata(&candidate).is_err() {
            break candidate;
        }
        offset += 1;
    };
    if let Err(error) = std::fs::rename(&temporary, &final_path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(io_step("publish version")(error));
    }

    // Sidecars are informative: a failure to write one never loses the version.
    let original = destination.to_string_lossy();
    let meta = serde_json::json!({ "originalPath": original });
    let _ = replace_text_file(&dir.join("meta.json"), &meta.to_string());
    let sidecar = serde_json::json!({
        "originalPath": original,
        "writtenBy": written_by.as_str(),
        "bytes": bytes,
        "backedUpAtUnixMillis": now_millis as u64,
    });
    let _ = write_text_file(&sidecar_of(&final_path), &sidecar.to_string());

    note_session_oldest(&dir, &final_path);
    prune(history_root, &dir, limits);
    Ok(BackupOutcome::Created(final_path))
}

fn remove_version(dir: &Path, version: &Version) {
    let path = dir.join(&version.name);
    let _ = std::fs::remove_file(sidecar_of(&path));
    let _ = std::fs::remove_file(path);
}

/// Enforce the per-file count in `own_dir`, then the total size across every
/// file's folder. Oldest goes first; the newest version of each file stays.
fn prune(history_root: &Path, own_dir: &Path, limits: &Limits) {
    let own = list_versions(own_dir);
    let keep = limits.max_versions.max(1);
    let protected = session_oldest_of(own_dir);
    let newest = own.last().map(|version| version.name.clone());
    // The protected version counts toward the bound, it is just never the one
    // removed: the oldest OTHER versions go first.
    let mut excess = own.len().saturating_sub(keep);
    for version in &own {
        if excess == 0 {
            break;
        }
        if Some(&version.name) == protected.as_ref() || Some(&version.name) == newest.as_ref() {
            continue;
        }
        remove_version(own_dir, version);
        excess -= 1;
    }

    let Ok(folders) = std::fs::read_dir(history_root) else {
        return;
    };
    // (folder, version, never pruned: the newest of its folder, or the oldest
    // this session created)
    let mut all: Vec<(PathBuf, Version, bool)> = Vec::new();
    for folder in folders.flatten() {
        let Ok(kind) = folder.file_type() else {
            continue;
        };
        if !kind.is_dir() {
            continue;
        }
        let versions = list_versions(&folder.path());
        let count = versions.len();
        let protected = session_oldest_of(&folder.path());
        for (index, version) in versions.into_iter().enumerate() {
            let keeps = index + 1 == count || protected.as_ref() == Some(&version.name);
            all.push((folder.path(), version, keeps));
        }
    }
    let mut total: u64 = all.iter().map(|(_, version, _)| version.bytes).sum();
    if total <= limits.max_total_bytes {
        return;
    }
    all.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    for (folder, version, newest_of_folder) in &all {
        if total <= limits.max_total_bytes {
            break;
        }
        if *newest_of_folder {
            continue;
        }
        remove_version(folder, version);
        total = total.saturating_sub(version.bytes);
    }
}

/// What a burst-starting version's sidecar says.
struct BurstStart {
    written_by: String,
    at_millis: u128,
}

fn read_burst_start(sidecar: &Path) -> Option<BurstStart> {
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(sidecar).ok()?).ok()?;
    Some(BurstStart {
        written_by: value.get("writtenBy")?.as_str()?.to_string(),
        at_millis: u128::from(value.get("backedUpAtUnixMillis")?.as_u64()?),
    })
}

/// Whether the bytes about to be replaced need no version of their own: the
/// writer is an automatic one, it is the same kind as the one that began the
/// burst, the burst began under a minute ago, and the file on disk is what this
/// process itself left there.
fn may_coalesce(
    written_by: WrittenBy,
    burst: Option<&BurstStart>,
    now_millis: u128,
    disk_is_our_last_write: bool,
) -> bool {
    let automatic = matches!(
        written_by,
        WrittenBy::Headless | WrittenBy::Mcp | WrittenBy::Autosave
    );
    let Some(burst) = burst else {
        return false;
    };
    automatic
        && disk_is_our_last_write
        && burst.written_by == written_by.as_str()
        && now_millis.saturating_sub(burst.at_millis) < u128::from(COALESCE_WINDOW_MILLIS)
}

/// What this process left at each path it replaced, by canonical identity.
static OWN_WRITES: Mutex<Option<HashMap<PathBuf, crate::disk_fingerprint::DiskFingerprint>>> =
    Mutex::new(None);
const MAX_TRACKED_PATHS: usize = 512;

/// The file at `path` has just been replaced by this process and looked like
/// `fingerprint` then: remember it, so a later replace can tell its own bytes
/// from somebody else's.
pub fn note_own_write(path: &Path, fingerprint: crate::disk_fingerprint::DiskFingerprint) {
    if !version_history_enabled() {
        return;
    }
    let identity = canonical_identity(path);
    let mut guard = OWN_WRITES
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() >= MAX_TRACKED_PATHS && !map.contains_key(&identity) {
        map.clear();
    }
    map.insert(identity, fingerprint);
}

/// Whether the file at `path` is exactly what [`note_own_write`] recorded.
fn is_own_last_write(path: &Path) -> bool {
    let Ok(current) = crate::disk_fingerprint::DiskFingerprint::capture(path) else {
        return false;
    };
    let guard = OWN_WRITES
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    guard
        .as_ref()
        .and_then(|map| map.get(&canonical_identity(path)))
        == Some(&current)
}

/// The oldest version this process created for each history folder: the file
/// as it was before the session began. Never pruned.
static SESSION_OLDEST: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);

fn note_session_oldest(dir: &Path, version: &Path) {
    let Some(name) = version
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return;
    };
    let mut guard = SESSION_OLDEST
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    guard
        .get_or_insert_with(HashMap::new)
        .entry(dir.to_path_buf())
        .or_insert(name);
}

fn session_oldest_of(dir: &Path) -> Option<String> {
    let guard = SESSION_OLDEST
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    guard.as_ref().and_then(|map| map.get(dir)).cloned()
}

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Turn on version backups for this process. Only hosts that own a user's
/// documents call it (the desktop and the headless `--mcp` server); the web
/// daemon never does, so tenant documents never share one history.
pub fn enable_version_history() {
    ENABLED.store(true, Ordering::SeqCst);
}

pub fn version_history_enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

thread_local! {
    static ORIGIN: Cell<Option<WrittenBy>> = const { Cell::new(None) };
}

/// Restores the previous origin on drop.
struct OriginGuard(Option<WrittenBy>);

impl Drop for OriginGuard {
    fn drop(&mut self) {
        ORIGIN.with(|cell| cell.set(self.0));
    }
}

/// Run `f` with every backup on this thread attributed to `by`.
pub fn with_origin<T>(by: WrittenBy, f: impl FnOnce() -> T) -> T {
    let _guard = OriginGuard(ORIGIN.with(|cell| cell.replace(Some(by))));
    f()
}

/// [`with_origin`] that leaves an origin an outer caller already chose alone.
pub fn with_default_origin<T>(by: WrittenBy, f: impl FnOnce() -> T) -> T {
    if ORIGIN.with(Cell::get).is_some() {
        f()
    } else {
        with_origin(by, f)
    }
}

/// Called by every writer right before it replaces `destination`. Does
/// nothing unless [`enable_version_history`] was called; never fails the save.
pub fn backup_before_replace(destination: &Path) {
    if !version_history_enabled() {
        return;
    }
    let Some(settings) = crate::settings_io::settings_dir() else {
        return;
    };
    // The app's own state (recovery snapshots, templates, this history) is not
    // a user document.
    if canonical_identity(destination).starts_with(canonical_identity(&settings)) {
        return;
    }
    let written_by = ORIGIN.with(Cell::get).unwrap_or(WrittenBy::Other);
    match backup_existing(
        &history_root(&settings),
        destination,
        written_by,
        &Limits::default(),
    ) {
        Ok(BackupOutcome::Created(version)) => eprintln!(
            "[history] kept the previous {} as {}",
            destination.display(),
            version.display()
        ),
        Ok(BackupOutcome::SkippedTooLarge { bytes }) => eprintln!(
            "[history] {} is {bytes} bytes, above the backup limit; saving without a backup",
            destination.display()
        ),
        Ok(_) => {}
        Err(error) => eprintln!(
            "[history] backup of {} failed ({error}); saving anyway",
            destination.display()
        ),
    }
}

#[cfg(test)]
#[path = "version_backup_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "version_backup_burst_tests.rs"]
mod burst_tests;
