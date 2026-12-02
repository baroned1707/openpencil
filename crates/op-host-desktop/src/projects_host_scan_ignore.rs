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
//! * if the file has ANY negation (`!pattern`) the whole file is ignored, because
//!   a re-included folder must never be hidden by a rule read in isolation;
//! * a file larger than 256 KiB, or one that cannot be read, is ignored.
//!
//! Missing a rule only costs scan time (the old behaviour); the subset can never
//! hide a folder git does not ignore.

use std::collections::HashSet;
use std::path::Path;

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
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        if lines.iter().any(|line| line.starts_with('!')) {
            return Self::default();
        }
        let mut rules = Self::default();
        for line in lines {
            rules.add(line);
        }
        rules
    }

    fn add(&mut self, line: &str) {
        if line.contains(['*', '?', '[', ']', '\\']) {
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

#[cfg(test)]
#[path = "projects_host_scan_ignore_tests.rs"]
mod tests;
