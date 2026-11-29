//! Sandboxed workspace file tools. Every path is resolved and must stay inside a workspace
//! folder (symlinks and `..` cannot escape). Writes are planned first (diff preview) and applied
//! only after the permission layer allows them.

use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const READ_MAX_BYTES: usize = 200_000;
pub const GREP_MAX_MATCHES: usize = 50;
pub const GLOB_MAX_RESULTS: usize = 200;
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", "build", ".next", "__pycache__", ".venv", ".idea", ".vscode"];

#[derive(Debug, thiserror::Error)]
pub enum WsError {
    #[error("no workspace folder is open")]
    NoWorkspace,
    #[error("path is outside the workspace: {0}")]
    Outside(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    Other(String),
}

type R<T> = Result<T, WsError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffKind {
    Add,
    Del,
    Ctx,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

/// A prepared file change: what the file will contain and the diff to show the user.
#[derive(Debug, Clone)]
pub struct WritePlan {
    pub path: PathBuf,
    pub display: String,
    /// What the file contained before (`None` = the file did not exist). Kept so the edit can be undone.
    pub before: Option<String>,
    pub new_content: String,
    pub diff: Vec<DiffLine>,
    pub added: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Workspace {
    roots: Vec<PathBuf>,
}

impl Workspace {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        let roots = roots.into_iter().filter_map(|r| dunce::canonicalize(r).ok()).collect();
        Self { roots }
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    fn primary(&self) -> R<&PathBuf> {
        self.roots.first().ok_or(WsError::NoWorkspace)
    }

    /// Resolve a (relative or absolute) path and prove it is inside a workspace root.
    pub fn resolve(&self, p: &str) -> R<PathBuf> {
        let base = self.primary()?;
        let raw = Path::new(p.trim());
        let joined = if raw.is_absolute() { raw.to_path_buf() } else { base.join(raw) };
        // Normalise `.` and `..` lexically first.
        let mut norm = PathBuf::new();
        for c in joined.components() {
            match c {
                Component::ParentDir => { norm.pop(); }
                Component::CurDir => {}
                other => norm.push(other.as_os_str()),
            }
        }
        // Canonicalise the deepest existing ancestor so symlinks are resolved too.
        let mut existing = norm.clone();
        let mut tail: Vec<std::ffi::OsString> = Vec::new();
        while !existing.exists() {
            match existing.file_name() {
                Some(n) => { tail.push(n.to_os_string()); existing.pop(); }
                None => break,
            }
        }
        let mut real = dunce::canonicalize(&existing).map_err(|_| WsError::NotFound(p.into()))?;
        for t in tail.into_iter().rev() {
            real.push(t);
        }
        if self.roots.iter().any(|r| real.starts_with(r)) {
            Ok(real)
        } else {
            Err(WsError::Outside(p.into()))
        }
    }

    pub fn display(&self, p: &Path) -> String {
        for r in &self.roots {
            if let Ok(rel) = p.strip_prefix(r) {
                let s = rel.to_string_lossy().replace('\\', "/");
                return if s.is_empty() { ".".into() } else { s };
            }
        }
        p.to_string_lossy().into_owned()
    }

    pub fn list_dir(&self, p: &str) -> R<Vec<Entry>> {
        let dir = self.resolve(if p.trim().is_empty() { "." } else { p })?;
        let mut out: Vec<Entry> = fs::read_dir(&dir)
            .map_err(|_| WsError::NotFound(p.into()))?
            .filter_map(|e| e.ok())
            .map(|e| {
                let path = e.path();
                Entry { name: e.file_name().to_string_lossy().into_owned(), path: self.display(&path), is_dir: path.is_dir() }
            })
            .filter(|e| !(e.is_dir && SKIP_DIRS.contains(&e.name.as_str())))
            .collect();
        out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        Ok(out)
    }

    /// Returns (text, truncated). Refuses binary files.
    pub fn read_file(&self, p: &str) -> R<(String, bool)> {
        let path = self.resolve(p)?;
        let bytes = fs::read(&path).map_err(|_| WsError::NotFound(p.into()))?;
        if bytes.contains(&0) {
            return Err(WsError::Other("binary file, not shown".into()));
        }
        let truncated = bytes.len() > READ_MAX_BYTES;
        let slice = &bytes[..bytes.len().min(READ_MAX_BYTES)];
        Ok((String::from_utf8_lossy(slice).into_owned(), truncated))
    }

    fn walk(&self, f: &mut dyn FnMut(&Path) -> bool) {
        fn rec(dir: &Path, f: &mut dyn FnMut(&Path) -> bool) -> bool {
            let Ok(rd) = fs::read_dir(dir) else { return true };
            let mut items: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
            items.sort();
            for p in items {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if p.is_dir() {
                    if SKIP_DIRS.contains(&name.as_str()) || p.is_symlink() {
                        continue;
                    }
                    if !rec(&p, f) {
                        return false;
                    }
                } else if !f(&p) {
                    return false;
                }
            }
            true
        }
        for r in &self.roots {
            if !rec(r, f) {
                break;
            }
        }
    }

    /// Files whose path contains `query` (case-insensitive), shortest paths first. For `@` mentions.
    pub fn find_files(&self, query: &str, limit: usize) -> Vec<String> {
        let q = query.trim().to_lowercase();
        let mut all: Vec<String> = Vec::new();
        self.walk(&mut |p| {
            let d = self.display(p);
            if q.is_empty() || d.to_lowercase().contains(&q) {
                all.push(d);
            }
            all.len() < 2000
        });
        all.sort_by(|a, b| a.len().cmp(&b.len()).then(a.cmp(b)));
        all.truncate(limit);
        all
    }

    pub fn glob(&self, pattern: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.walk(&mut |p| {
            let d = self.display(p);
            if glob_match(pattern, &d) {
                out.push(d);
            }
            out.len() < GLOB_MAX_RESULTS
        });
        out
    }

    /// Case-insensitive literal search. Returns `path:line: text`.
    pub fn grep(&self, needle: &str) -> Vec<String> {
        let n = needle.to_lowercase();
        let mut out = Vec::new();
        if n.is_empty() {
            return out;
        }
        self.walk(&mut |p| {
            if fs::metadata(p).map(|m| m.len() > 1_000_000).unwrap_or(true) {
                return true;
            }
            if let Ok(bytes) = fs::read(p) {
                if bytes.contains(&0) {
                    return true;
                }
                let text = String::from_utf8_lossy(&bytes);
                for (i, line) in text.lines().enumerate() {
                    if line.to_lowercase().contains(&n) {
                        out.push(format!("{}:{}: {}", self.display(p), i + 1, line.trim().chars().take(200).collect::<String>()));
                        if out.len() >= GREP_MAX_MATCHES {
                            return false;
                        }
                    }
                }
            }
            true
        });
        out
    }

    /// Plan replacing exactly one occurrence of `old` with `new`.
    pub fn plan_edit(&self, p: &str, old: &str, new: &str) -> R<WritePlan> {
        let path = self.resolve(p)?;
        let before = fs::read_to_string(&path).map_err(|_| WsError::NotFound(p.into()))?;
        let count = before.matches(old).count();
        if count == 0 {
            return Err(WsError::Other("the text to replace was not found; read the file again and copy it exactly".into()));
        }
        if count > 1 {
            return Err(WsError::Other(format!("the text to replace appears {count} times; include more surrounding lines so it is unique")));
        }
        let after = before.replacen(old, new, 1);
        Ok(self.make_plan(path, Some(before), after))
    }

    /// Plan creating or overwriting a file.
    pub fn plan_write(&self, p: &str, content: &str) -> R<WritePlan> {
        let path = self.resolve(p)?;
        let before = fs::read_to_string(&path).ok();
        Ok(self.make_plan(path, before, content.to_string()))
    }

    fn make_plan(&self, path: PathBuf, before: Option<String>, after: String) -> WritePlan {
        let diff = TextDiff::from_lines(before.as_deref().unwrap_or(""), &after);
        let mut lines = Vec::new();
        let (mut added, mut removed) = (0, 0);
        for group in diff.grouped_ops(2) {
            if !lines.is_empty() {
                lines.push(DiffLine { kind: DiffKind::Ctx, text: "…".into() });
            }
            for op in group {
                for ch in diff.iter_changes(&op) {
                    let kind = match ch.tag() {
                        ChangeTag::Insert => { added += 1; DiffKind::Add }
                        ChangeTag::Delete => { removed += 1; DiffKind::Del }
                        ChangeTag::Equal => DiffKind::Ctx,
                    };
                    lines.push(DiffLine { kind, text: ch.value().trim_end_matches('\n').to_string() });
                }
            }
        }
        WritePlan { display: self.display(&path), path, before, new_content: after, diff: lines, added, removed }
    }

    /// Undo an applied change. Refuses if the file was changed again since (it would destroy newer work).
    pub fn undo(&self, path: &Path, before: &Option<String>, after: &str) -> R<()> {
        let real = self.resolve(&path.to_string_lossy())?;
        match fs::read_to_string(&real) {
            Ok(now) if now != after => return Err(WsError::Other("The file changed again after this edit, so undoing it would overwrite newer changes.".into())),
            Err(_) if before.is_some() => return Err(WsError::Other("The file no longer exists.".into())),
            _ => {}
        }
        match before {
            Some(text) => fs::write(&real, text).map_err(|e| WsError::Other(e.to_string())),
            None => fs::remove_file(&real).map_err(|e| WsError::Other(e.to_string())),
        }
    }

    /// First of SNUGBOLT.md / AGENTS.md / CLAUDE.md in the main workspace folder, capped in size.
    /// Gives the model project-specific rules (how to run tests, code style) like Claude Code's CLAUDE.md.
    pub fn project_instructions(&self, max_chars: usize) -> Option<(String, String)> {
        let root = self.roots.first()?;
        for name in ["SNUGBOLT.md", "AGENTS.md", "CLAUDE.md"] {
            if let Ok(text) = fs::read_to_string(root.join(name)) {
                let t = text.trim();
                if t.is_empty() {
                    continue;
                }
                let cut: String = t.chars().take(max_chars).collect();
                return Some((name.to_string(), if t.chars().count() > max_chars { format!("{cut}\n[cut]") } else { cut }));
            }
        }
        None
    }

    pub fn apply(&self, plan: &WritePlan) -> R<()> {
        // Re-check containment at apply time.
        let again = self.resolve(&plan.path.to_string_lossy())?;
        if let Some(parent) = again.parent() {
            fs::create_dir_all(parent).map_err(|e| WsError::Other(e.to_string()))?;
        }
        fs::write(&again, &plan.new_content).map_err(|e| WsError::Other(e.to_string()))
    }
}

/// `*` = any chars except `/`, `**` = any chars including `/`, `?` = one char.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    fn m(p: &[u8], t: &[u8]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some(b'*') => {
                let double = p.get(1) == Some(&b'*');
                let rest = if double { &p[2..] } else { &p[1..] };
                let rest = if double && rest.first() == Some(&b'/') { &rest[1..] } else { rest };
                (0..=t.len()).any(|i| (double || !t[..i].contains(&b'/')) && m(rest, &t[i..]))
            }
            Some(b'?') => !t.is_empty() && t[0] != b'/' && m(&p[1..], &t[1..]),
            Some(c) => t.first() == Some(c) && m(&p[1..], &t[1..]),
        }
    }
    m(pattern.replace('\\', "/").as_bytes(), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws() -> (tempfile::TempDir, Workspace) {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("src")).unwrap();
        fs::write(d.path().join("src/main.rs"), "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
        fs::write(d.path().join("README.md"), "# Demo\nhello world\n").unwrap();
        fs::create_dir_all(d.path().join("node_modules/x")).unwrap();
        fs::write(d.path().join("node_modules/x/junk.js"), "hello").unwrap();
        let w = Workspace::new(vec![d.path().to_path_buf()]);
        (d, w)
    }

    #[test]
    fn reads_and_lists_inside_workspace() {
        let (_d, w) = ws();
        assert!(w.read_file("src/main.rs").unwrap().0.contains("println"));
        let names: Vec<_> = w.list_dir(".").unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["src", "README.md"], "dirs first, node_modules hidden");
    }

    #[test]
    fn cannot_escape_the_workspace() {
        let (d, w) = ws();
        assert!(matches!(w.resolve("../etc/passwd"), Err(WsError::Outside(_))));
        assert!(matches!(w.resolve("/etc/passwd"), Err(WsError::Outside(_))));
        assert!(matches!(w.resolve("src/../../x"), Err(WsError::Outside(_))));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", d.path().join("link")).unwrap();
            assert!(matches!(w.resolve("link/passwd"), Err(WsError::Outside(_))), "symlink escape");
        }
        assert!(w.resolve("new/dir/file.txt").is_ok(), "new files inside are fine");
    }

    #[test]
    fn glob_and_grep_skip_junk_dirs() {
        let (_d, w) = ws();
        assert_eq!(w.glob("src/**/*.rs"), vec!["src/main.rs"]);
        assert_eq!(w.glob("*.md"), vec!["README.md"]);
        let hits = w.grep("HELLO");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].starts_with("README.md:2:"));
    }

    #[test]
    fn edit_must_match_exactly_once_and_shows_a_diff() {
        let (_d, w) = ws();
        let plan = w.plan_edit("src/main.rs", "\"hi\"", "\"hello\"").unwrap();
        assert_eq!((plan.added, plan.removed), (1, 1));
        assert!(plan.diff.iter().any(|l| l.kind == DiffKind::Add && l.text.contains("hello")));
        assert!(w.plan_edit("src/main.rs", "nope", "x").is_err());
        assert!(w.plan_edit("src/main.rs", "n", "x").is_err(), "ambiguous match rejected");
        w.apply(&plan).unwrap();
        assert!(w.read_file("src/main.rs").unwrap().0.contains("\"hello\""));
    }

    #[test]
    fn write_creates_new_file_with_all_lines_added() {
        let (_d, w) = ws();
        let plan = w.plan_write("docs/new.txt", "a\nb\n").unwrap();
        assert_eq!((plan.added, plan.removed), (2, 0));
        w.apply(&plan).unwrap();
        assert_eq!(w.read_file("docs/new.txt").unwrap().0, "a\nb\n");
    }

    #[test]
    fn undo_restores_the_old_text_or_removes_a_new_file() {
        let (d, w) = ws();
        let plan = w.plan_edit("src/main.rs", "\"hi\"", "\"yo\"").unwrap();
        w.apply(&plan).unwrap();
        w.undo(&plan.path, &plan.before, &plan.new_content).unwrap();
        assert!(w.read_file("src/main.rs").unwrap().0.contains("\"hi\""));

        let np = w.plan_write("fresh.txt", "x").unwrap();
        assert!(np.before.is_none());
        w.apply(&np).unwrap();
        w.undo(&np.path, &np.before, &np.new_content).unwrap();
        assert!(!d.path().join("fresh.txt").exists());
    }

    #[test]
    fn undo_refuses_when_the_file_changed_again() {
        let (d, w) = ws();
        let plan = w.plan_write("a.txt", "one").unwrap();
        w.apply(&plan).unwrap();
        std::fs::write(d.path().join("a.txt"), "someone else edited this").unwrap();
        assert!(w.undo(&plan.path, &plan.before, &plan.new_content).is_err());
        assert_eq!(std::fs::read_to_string(d.path().join("a.txt")).unwrap(), "someone else edited this");
    }

    #[test]
    fn project_instructions_prefers_snugbolt_md_and_is_capped() {
        let (d, w) = ws();
        assert!(w.project_instructions(100).is_none());
        std::fs::write(d.path().join("CLAUDE.md"), "claude rules").unwrap();
        assert_eq!(w.project_instructions(100).unwrap().0, "CLAUDE.md");
        std::fs::write(d.path().join("SNUGBOLT.md"), "x".repeat(50)).unwrap();
        let (name, text) = w.project_instructions(10).unwrap();
        assert_eq!(name, "SNUGBOLT.md");
        assert!(text.starts_with("xxxxxxxxxx") && text.ends_with("[cut]"));
    }

    #[test]
    fn find_files_matches_substrings_shortest_first() {
        let (_d, w) = ws();
        assert_eq!(w.find_files("main", 5), vec!["src/main.rs"]);
        assert_eq!(w.find_files("READ", 5), vec!["README.md"]);
        assert_eq!(w.find_files("", 1).len(), 1);
        assert!(w.find_files("zzz-nothing", 5).is_empty());
        assert!(w.find_files("junk", 5).is_empty(), "node_modules is skipped");
    }

    #[test]
    fn glob_matcher_basics() {
        assert!(glob_match("**/*.rs", "src/a/b.rs"));
        assert!(glob_match("src/*.rs", "src/a.rs"));
        assert!(!glob_match("src/*.rs", "src/a/b.rs"));
        assert!(glob_match("?.txt", "a.txt"));
    }
}
