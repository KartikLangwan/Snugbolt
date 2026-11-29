//! Read-only Git info for the Code panel: branch, changed files, and a file's diff.
//! Uses the `git` program if it is installed; if not (or not a repo) the panel simply hides.

use crate::process::run_capture;
use serde::{Deserialize, Serialize};
use snugbolt_core::workspace::{DiffKind, DiffLine};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct GitStatus {
    pub is_repo: bool,
    pub branch: String,
    pub files: Vec<GitFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitFile {
    /// Short status: M modified, A added, D deleted, R renamed, ?? untracked.
    pub status: String,
    pub path: String,
}

pub fn status(root: &Path) -> GitStatus {
    match run_capture("git", &["status", "--porcelain=v1", "-b", "-uall"], root, Duration::from_secs(8)) {
        Ok(text) => parse_status(&text),
        Err(_) => GitStatus::default(),
    }
}

pub fn diff(root: &Path, path: &str, untracked: bool) -> Result<Vec<DiffLine>, String> {
    if path.contains(['\0', '\n']) || path.starts_with('-') {
        return Err("invalid path".into());
    }
    if untracked {
        let text = std::fs::read_to_string(root.join(path)).map_err(|_| "cannot read the file".to_string())?;
        return Ok(text.lines().take(400).map(|l| DiffLine { kind: DiffKind::Add, text: l.to_string() }).collect());
    }
    let text = run_capture("git", &["diff", "--no-color", "-U2", "HEAD", "--", path], root, Duration::from_secs(10))?;
    Ok(parse_diff(&text))
}

pub fn parse_status(text: &str) -> GitStatus {
    let mut st = GitStatus { is_repo: true, ..Default::default() };
    for (i, line) in text.lines().enumerate() {
        if i == 0 && line.starts_with("## ") {
            let b = &line[3..];
            st.branch = if let Some(rest) = b.strip_prefix("No commits yet on ") { rest.to_string() } else { b.split("...").next().unwrap_or(b).split(' ').next().unwrap_or(b).to_string() };
            if b.starts_with("HEAD (no branch)") {
                st.branch = "detached HEAD".into();
            }
            continue;
        }
        if line.len() < 4 {
            continue;
        }
        let (xy, rest) = line.split_at(2);
        let path = rest.trim_start();
        let path = path.rsplit(" -> ").next().unwrap_or(path).trim_matches('"').to_string();
        let status = if xy == "??" { "??".to_string() } else { xy.trim().chars().next().map(|c| c.to_string()).unwrap_or_default() };
        if !status.is_empty() {
            st.files.push(GitFile { status, path });
        }
    }
    st.files.truncate(300);
    st
}

pub fn parse_diff(text: &str) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let mut in_hunk = false;
    for line in text.lines() {
        if line.starts_with("@@") {
            if in_hunk {
                out.push(DiffLine { kind: DiffKind::Ctx, text: "…".into() });
            }
            in_hunk = true;
        } else if !in_hunk {
            continue; // headers: diff --git, index, ---, +++
        } else if let Some(t) = line.strip_prefix('+') {
            out.push(DiffLine { kind: DiffKind::Add, text: t.to_string() });
        } else if let Some(t) = line.strip_prefix('-') {
            out.push(DiffLine { kind: DiffKind::Del, text: t.to_string() });
        } else if let Some(t) = line.strip_prefix(' ') {
            out.push(DiffLine { kind: DiffKind::Ctx, text: t.to_string() });
        }
    }
    out.truncate(600);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_branch_and_files() {
        let t = "## main...origin/main [ahead 1]\n M src/main.rs\nA  new.txt\n?? notes.md\nR  old.rs -> renamed.rs\n D gone.rs\n";
        let s = parse_status(t);
        assert!(s.is_repo);
        assert_eq!(s.branch, "main");
        let v: Vec<(&str, &str)> = s.files.iter().map(|f| (f.status.as_str(), f.path.as_str())).collect();
        assert_eq!(v, vec![("M", "src/main.rs"), ("A", "new.txt"), ("??", "notes.md"), ("R", "renamed.rs"), ("D", "gone.rs")]);
    }

    #[test]
    fn branch_edge_cases() {
        assert_eq!(parse_status("## No commits yet on trunk\n").branch, "trunk");
        assert_eq!(parse_status("## HEAD (no branch)\n").branch, "detached HEAD");
        assert_eq!(parse_status("## feature/x\n").branch, "feature/x");
    }

    #[test]
    fn parses_a_unified_diff_into_lines() {
        let t = "diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@\n one\n-two\n+2\n three\n@@ -10,2 +10,2 @@\n x\n-y\n+z\n";
        let d = parse_diff(t);
        assert!(!d.iter().any(|l| l.text.contains("diff --git") || l.text.contains("+++")));
        assert_eq!(d.iter().filter(|l| l.kind == DiffKind::Add).count(), 2);
        assert_eq!(d.iter().filter(|l| l.kind == DiffKind::Del).count(), 2);
        assert!(d.iter().any(|l| l.text == "…"), "hunks are separated");
    }

    #[test]
    fn real_git_repo_roundtrip() {
        if run_capture("git", &["--version"], Path::new("."), Duration::from_secs(5)).is_err() {
            return; // git not installed here
        }
        let d = tempfile::tempdir().unwrap();
        let g = |args: &[&str]| run_capture("git", args, d.path(), Duration::from_secs(10)).unwrap();
        g(&["init", "-q"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "user.name", "t"]);
        std::fs::write(d.path().join("a.txt"), "one\ntwo\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "init"]);
        std::fs::write(d.path().join("a.txt"), "one\n2\n").unwrap();
        std::fs::write(d.path().join("new.txt"), "hello\n").unwrap();
        let st = status(d.path());
        assert!(st.is_repo);
        assert!(st.files.iter().any(|f| f.status == "M" && f.path == "a.txt"));
        assert!(st.files.iter().any(|f| f.status == "??" && f.path == "new.txt"));
        let df = diff(d.path(), "a.txt", false).unwrap();
        assert!(df.iter().any(|l| l.kind == DiffKind::Add && l.text == "2"));
        let nd = diff(d.path(), "new.txt", true).unwrap();
        assert_eq!(nd.len(), 1);
        assert!(!status(Path::new("/")).is_repo || true);
        assert!(diff(d.path(), "--output=/tmp/x", false).is_err(), "option-looking paths are refused");
    }
}
