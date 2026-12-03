//! The directories a project's own root `.gitignore` says are not part of it.
//!
//! The tree walk already skips a fixed list of dependency / build folders, but
//! a project can carry others that are huge and never hold designs: a decompiled
//! Android app (`jadx-out`, 230k files in one real project), a data dump, a
//! vendored SDK. Those blew the walk's entry cap, so the dock showed "Slow
//! folder: partial list". Git already knows which folders those are, so the
//! walk reads the root `.gitignore` for them.
//!
//! This is deliberately a small subset, not a gitignore engine (git is never run):
//!
//! * only the ROOT `.gitignore` is read (nested ones and `info/exclude` are not);
//! * only plain names and plain paths count: `jadx-out/`, `/spike/out`,
//!   `generated`. Any pattern with `* ? [ ] \` or `**` is left out;
//! * a plain name (no `/` except a trailing one) matches a directory of that
//!   name at any depth; a pattern with a `/` in front or in the middle is
//!   anchored to the root;
//! * a negation (`!pattern`) is never applied, but it removes every plain rule it
//!   could re-include something under, or that sits under something it
//!   re-includes; every other rule stays. A real project can carry a handful of
//!   negations (`!.env.example`, `!/apps/mobile/modules/*/ios/`) next to many big
//!   ignored folders, and dropping the whole file because of them let one 230k
//!   entry folder use up the walk's entry budget. A negation is read like this:
//!   its literal prefix is the leading `/`-separated segments before the first
//!   one holding a wildcard. No literal prefix (`!*/keep/`, `!**/x`, `!*.keep`,
//!   or a malformed line) can relate to anything, so no rule is kept. A plain
//!   name (`!keep`) removes the rules naming it, as a name or as a path segment.
//!   An anchored path removes the anchored rules that equal, contain or sit
//!   inside its literal prefix, and the name rules equal to any of its segments
//!   (a wildcard segment counts as equal to every name it can match);
//! * a file larger than 256 KiB, or one that cannot be read, is ignored.
//!
//! Missing a rule only costs scan time (the old behaviour); the subset can never
//! hide a folder git does not ignore. Rules are compared segment by segment,
//! never as text, so `/spike/out/` is not related to `!/spike/outside/x/`.

use std::collections::HashSet;
use std::path::Path;

/// Characters that make a pattern more than a plain name or path.
const WILDCARDS: [char; 5] = ['*', '?', '[', ']', '\\'];

/// A `.gitignore` bigger than this is not read.
const MAX_FILE_BYTES: u64 = 256 * 1024;

/// Plain directory rules of one project root.
#[derive(Debug, Default, Clone)]
pub(crate) struct RootIgnore {
    /// Names that match a directory at any depth.
    names: HashSet<String>,
    /// Root-relative paths (`/`-separated, no leading or trailing slash).
    anchored: HashSet<String>,
}

impl RootIgnore {
    /// Reads `<root>/.gitignore`; no file or an unusable one gives no rules.
    pub(crate) fn load(root: &Path) -> Self {
        let path = root.join(".gitignore");
        let usable = std::fs::metadata(&path)
            .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_FILE_BYTES);
        if !usable {
            return Self::default();
        }
        std::fs::read_to_string(&path)
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub(crate) fn parse(text: &str) -> Self {
        let mut rules = Self::default();
        let mut negations = Vec::new();
        let lines = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'));
        for line in lines {
            match line.strip_prefix('!') {
                Some(pattern) => negations.push(Negation::parse(pattern)),
                None => rules.add(line),
            }
        }
        rules.drop_reachable(&negations);
        rules
    }

    /// Removes every rule a negation could re-include something under.
    fn drop_reachable(&mut self, negations: &[Negation]) {
        if negations
            .iter()
            .any(|negation| matches!(negation, Negation::Anything))
        {
            self.names.clear();
            self.anchored.clear();
            return;
        }
        self.names
            .retain(|name| !negations.iter().any(|negation| negation.reaches_name(name)));
        self.anchored.retain(|path| {
            let segments: Vec<&str> = path.split('/').collect();
            !negations
                .iter()
                .any(|negation| negation.reaches_path(&segments))
        });
    }

    fn add(&mut self, line: &str) {
        if line.contains(WILDCARDS) {
            return;
        }
        let trimmed = line.trim_end_matches('/');
        let anchored = trimmed.starts_with('/') || trimmed.contains('/');
        let path = trimmed.trim_start_matches('/');
        if path.is_empty()
            || path == "."
            || path.split('/').any(|part| part.is_empty() || part == "..")
        {
            return;
        }
        if anchored {
            self.anchored.insert(path.to_string());
        } else {
            self.names.insert(path.to_string());
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.names.is_empty() && self.anchored.is_empty()
    }

    /// Whether the directory `name`, found at `relative` below the root
    /// (`/`-separated, ending in `name`), is ignored.
    pub(crate) fn skips(&self, name: &str, relative: &str) -> bool {
        self.names.contains(name) || self.anchored.contains(relative)
    }
}

/// One `!pattern` line, reduced to what decides which plain rules it can touch.
enum Negation {
    /// No literal prefix (or a malformed line): it could relate to any rule.
    Anything,
    Path {
        /// The pattern's `/`-separated segments.
        segments: Vec<String>,
        /// How many leading segments hold no wildcard (at least 1).
        literal_len: usize,
        /// A leading or inner `/` ties the pattern to the root.
        anchored: bool,
    },
}

impl Negation {
    /// `pattern` is the line without its `!`.
    fn parse(pattern: &str) -> Self {
        let trimmed = pattern.trim_end_matches('/');
        let anchored = trimmed.starts_with('/') || trimmed.contains('/');
        let path = trimmed.trim_start_matches('/');
        let segments: Vec<String> = path.split('/').map(str::to_string).collect();
        let malformed = segments
            .iter()
            .any(|part| part.is_empty() || part == "." || part == "..");
        let literal_len = segments
            .iter()
            .take_while(|part| !part.contains(WILDCARDS))
            .count();
        if malformed || literal_len == 0 {
            return Self::Anything;
        }
        Self::Path {
            segments,
            literal_len,
            anchored,
        }
    }

    /// Whether a name rule (matches a directory of that name at any depth) could
    /// be undone by this negation.
    fn reaches_name(&self, name: &str) -> bool {
        match self {
            Self::Anything => true,
            Self::Path { segments, .. } => segments
                .iter()
                .any(|segment| segment_may_match(segment, name)),
        }
    }

    /// Whether an anchored rule (the path's segments) could be undone by this
    /// negation.
    fn reaches_path(&self, rule: &[&str]) -> bool {
        match self {
            Self::Anything => true,
            Self::Path {
                segments,
                anchored: false,
                ..
            } => rule.iter().any(|part| *part == segments[0]),
            Self::Path {
                segments,
                literal_len,
                ..
            } => {
                let prefix = &segments[..*literal_len];
                let shared = rule.len().min(prefix.len());
                // One of the two paths is a segment-wise prefix of the other.
                rule[..shared]
                    .iter()
                    .zip(&prefix[..shared])
                    .all(|(left, right)| *left == right.as_str())
            }
        }
    }
}

/// Whether the negation segment `pattern` can stand for the directory `name`.
/// A plain segment must be equal; a glob is tested for `*` and `?`, and any
/// other glob syntax counts as a match, so a rule is only ever dropped too often.
fn segment_may_match(pattern: &str, name: &str) -> bool {
    if !pattern.contains(WILDCARDS) {
        return pattern == name;
    }
    if pattern.contains(['[', ']', '\\']) {
        return true;
    }
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = name.chars().collect();
    let (mut pattern_at, mut text_at) = (0, 0);
    // Where the last `*` sat and which text position it currently covers up to.
    let mut star: Option<(usize, usize)> = None;
    while text_at < text.len() {
        match pattern.get(pattern_at) {
            Some('*') => {
                star = Some((pattern_at, text_at));
                pattern_at += 1;
            }
            Some(&symbol) if symbol == '?' || symbol == text[text_at] => {
                pattern_at += 1;
                text_at += 1;
            }
            _ => match star {
                Some((star_at, covered)) => {
                    pattern_at = star_at + 1;
                    text_at = covered + 1;
                    star = Some((star_at, covered + 1));
                }
                None => return false,
            },
        }
    }
    pattern[pattern_at..].iter().all(|symbol| *symbol == '*')
}

#[cfg(test)]
#[path = "projects_host_scan_ignore_tests.rs"]
mod tests;
