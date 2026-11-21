//! The live MCP server's own log: `<settings dir>/logs/mcp-live.log`.
//!
//! It answers "what was the MCP server doing when it stopped answering": which
//! tool ran for how long on which document, who waited, who was refused, who
//! gave up. It carries times, tool names, document ids and labels, durations
//! and outcomes, and NEVER a request body, a token or file contents.
//!
//! The file is owner-only (0600) in an owner-only directory (0700). When it
//! would pass [`LOG_LIMIT_BYTES`] it is rotated: `mcp-live.log` becomes
//! `mcp-live.log.1`, the older ones shift up, and only [`LOG_KEEP`] rotated
//! files are kept besides the current one.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

pub(super) const LOG_FILE_NAME: &str = "mcp-live.log";
/// A log file is rotated before it would pass this size.
pub(super) const LOG_LIMIT_BYTES: u64 = 1024 * 1024;
/// Rotated files kept besides the current one (`.1` newest ... `.3` oldest).
pub(super) const LOG_KEEP: usize = 3;

struct LogFile {
    path: PathBuf,
    file: Option<File>,
    size: u64,
    limit: u64,
}

/// A line sink that may be switched off (no settings directory, or a test).
pub(super) struct McpLog {
    inner: Option<Mutex<LogFile>>,
}

impl McpLog {
    /// A log that drops every line.
    pub(super) fn disabled() -> Self {
        Self { inner: None }
    }

    /// The log in `dir`, created on demand. A directory that cannot be made or
    /// a file that cannot be opened leaves the log disabled: diagnosing the
    /// server must never stop it.
    pub(super) fn open(dir: &Path) -> Self {
        Self::open_with_limit(dir, LOG_LIMIT_BYTES)
    }

    pub(super) fn open_with_limit(dir: &Path, limit: u64) -> Self {
        match Self::try_open(dir, limit) {
            Ok(log) => Self {
                inner: Some(Mutex::new(log)),
            },
            Err(error) => {
                eprintln!(
                    "openpencil-desktop mcp: cannot open the log in {}: {error}",
                    dir.display()
                );
                Self::disabled()
            }
        }
    }

    fn try_open(dir: &Path, limit: u64) -> std::io::Result<LogFile> {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        let path = dir.join(LOG_FILE_NAME);
        let file = open_append(&path)?;
        let size = file.metadata()?.len();
        Ok(LogFile {
            path,
            file: Some(file),
            size,
            limit,
        })
    }

    /// Append `text` as one stamped line. Failures are swallowed.
    pub(super) fn line(&self, text: &str) {
        let Some(inner) = &self.inner else { return };
        let stamped = format!(
            "{} {}\n",
            crate::clock_time::local_date_time(SystemTime::now()),
            text.replace('\n', " ")
        );
        let mut log = inner.lock().unwrap_or_else(|p| p.into_inner());
        log.append(stamped.as_bytes());
    }
}

impl LogFile {
    fn append(&mut self, bytes: &[u8]) {
        if self.size > 0 && self.size + bytes.len() as u64 > self.limit {
            self.rotate();
        }
        if self.file.is_none() {
            self.file = open_append(&self.path).ok();
            self.size = 0;
        }
        if let Some(file) = &mut self.file {
            if file.write_all(bytes).is_ok() {
                self.size += bytes.len() as u64;
            }
        }
    }

    /// `.2` -> `.3`, `.1` -> `.2`, current -> `.1`; the oldest falls off.
    fn rotate(&mut self) {
        self.file = None;
        for index in (1..LOG_KEEP).rev() {
            let _ = std::fs::rename(self.numbered(index), self.numbered(index + 1));
        }
        let _ = std::fs::rename(&self.path, self.numbered(1));
        self.file = open_append(&self.path).ok();
        self.size = 0;
    }

    fn numbered(&self, index: usize) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(format!(".{index}"));
        PathBuf::from(name)
    }
}

fn open_append(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}
