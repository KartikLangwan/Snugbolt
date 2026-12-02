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

    /// Paths in the main folder are shown relative to it. Paths in other folders are shown in full, because
    /// relative paths are always resolved against the main folder (a short path there would point elsewhere).
    pub fn display(&self, p: &Path) -> String {
        if let Some(r) = self.roots.first() {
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
        // Only what can be shown is read (a 10 GB log file is not loaded into memory to show 200 KB of it).
        let mut bytes = Vec::new();
        use std::io::Read;
        fs::File::open(&path).and_then(|f| f.take(READ_MAX_BYTES as u64 + 1).read_to_end(&mut bytes)).map_err(|_| WsError::NotFound(p.into()))?;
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

    /// The shape of the project in at most `max_lines` lines: files at the top and one level down, deeper folders
    /// summarised as `folder/ (N files)`. Build and dependency folders are skipped (as everywhere in the workspace).
    pub fn project_map(&self, max_lines: usize) -> String {
        use std::collections::BTreeMap;
        let mut files: Vec<String> = Vec::new();
        self.walk(&mut |p| { files.push(self.display(p).replace('\\', "/")); files.len() < 20_000 });
        let mut lines: BTreeMap<String, usize> = BTreeMap::new(); // entry -> number of files under it (0 = a file)
        for f in &files {
            let parts: Vec<&str> = f.split('/').collect();
            let key = match parts.len() {
                0 | 1 => f.clone(),
                2 => f.clone(),
                _ => format!("{}/{}/", parts[0], parts[1]),
            };
            let n = lines.entry(key.clone()).or_insert(0);
            if key.ends_with('/') { *n += 1; }
        }
        let total = lines.len();
        let mut out: Vec<String> = lines.into_iter().take(max_lines).map(|(k, n)| if n > 0 { format!("{k} ({n} files)") } else { k }).collect();
        if total > max_lines { out.push(format!("... and {} more entries (use glob or list_dir to look further)", total - max_lines)); }
        if out.is_empty() { "(the project folder is empty)".into() } else { format!("{} files in the project:\n{}", files.len(), out.join("\n")) }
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
            // A link inside the folder that points outside of it is never read.
            if self.resolve(&p.to_string_lossy()).is_err() {
                return true;
            }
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
    /// Files with Windows line endings (CRLF) are matched and edited with CRLF, because models write `\n`.
    pub fn plan_edit(&self, p: &str, old: &str, new: &str) -> R<WritePlan> {
        let path = self.resolve(p)?;
        let before = read_text(&path, p)?;
        let crlf = before.contains("\r\n");
        let (old, new) = if crlf { (to_crlf(old), to_crlf(new)) } else { (old.to_string(), new.to_string()) };
        let mut count = before.matches(old.as_str()).count();
        let mut old = old;
        if count == 0 && !crlf && old.contains("\r\n") {
            // The model sent CRLF for a file that uses plain LF.
            old = old.replace("\r\n", "\n");
            count = before.matches(old.as_str()).count();
        }
        if count == 0 {
            // Small models often get indentation or trailing spaces slightly wrong. If the lines match when
            // whitespace at their ends is ignored, and only one place matches, edit that place.
            if let Some(after) = loose_replace(&before, &old, &new, crlf) {
                return Ok(self.make_plan(path, Some(before), after));
            }
            return Err(WsError::Other("the text to replace was not found; read the file again and copy it exactly".into()));
        }
        if count > 1 {
            return Err(WsError::Other(format!("the text to replace appears {count} times; include more surrounding lines so it is unique")));
        }
        let after = before.replacen(old.as_str(), &new, 1);
        Ok(self.make_plan(path, Some(before), after))
    }

    /// Plan creating or overwriting a file. An existing CRLF file keeps its CRLF line endings.
    pub fn plan_write(&self, p: &str, content: &str) -> R<WritePlan> {
        let path = self.resolve(p)?;
        if path.is_dir() {
            return Err(WsError::Other(format!("{p} is a folder, not a file")));
        }
        let before = if path.exists() { Some(read_text(&path, p)?) } else { None };
        let content = match &before {
            Some(b) if b.contains("\r\n") => to_crlf(content),
            _ => content.to_string(),
        };
        Ok(self.make_plan(path, before, content))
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
        // The user approved a diff against `before`. If the file changed since (the user kept working while
        // the approval was waiting), writing now would silently destroy that newer work.
        let now = fs::read_to_string(&again).ok();
        let unchanged = match (&plan.before, &now) {
            (Some(b), Some(n)) => b == n,
            (None, None) => true,
            (None, Some(_)) => false,
            (Some(_), None) => false,
        };
        if !unchanged {
            return Err(WsError::Other("the file changed after this edit was planned; read it again and redo the edit".into()));
        }
        if let Some(parent) = again.parent() {
            fs::create_dir_all(parent).map_err(|e| WsError::Other(e.to_string()))?;
        }
        fs::write(&again, &plan.new_content).map_err(|e| WsError::Other(e.to_string()))
    }
}

/// Replace the one block of lines in `text` that equals `old` when each line is trimmed. The replacement's
/// lines are re-indented by the difference between the file's and the model's first-line indentation.
fn loose_replace(text: &str, old: &str, new: &str, crlf: bool) -> Option<String> {
    let nl = if crlf { "\r\n" } else { "\n" };
    let lines: Vec<&str> = text.split(nl).collect();
    let want: Vec<&str> = old.split(nl).map(str::trim).collect::<Vec<_>>();
    let want: Vec<&str> = { let mut w = want; while w.first() == Some(&"") { w.remove(0); } while w.last() == Some(&"") { w.pop(); } w };
    if want.is_empty() || want.iter().all(|l| l.is_empty()) { return None; }
    let hits: Vec<usize> = (0..lines.len().saturating_sub(want.len() - 1)).filter(|&i| lines[i..i + want.len()].iter().map(|l| l.trim()).eq(want.iter().copied())).collect();
    if hits.len() != 1 { return None; }
    let at = hits[0];
    let file_indent: String = lines[at].chars().take_while(|c| c.is_whitespace()).collect();
    let old_first = old.split(nl).find(|l| !l.trim().is_empty()).unwrap_or("");
    let model_indent: String = old_first.chars().take_while(|c| c.is_whitespace()).collect();
    let fixed: Vec<String> = new.split(nl).map(|l| {
        if l.trim().is_empty() { String::new() }
        else if let Some(rest) = l.strip_prefix(model_indent.as_str()) { format!("{file_indent}{rest}") }
        else { format!("{file_indent}{}", l.trim_start()) }
    }).collect();
    let mut out: Vec<String> = lines[..at].iter().map(|s| s.to_string()).collect();
    if !(new.is_empty()) { out.extend(fixed); }
    out.extend(lines[at + want.len()..].iter().map(|s| s.to_string()));
    Some(out.join(nl))
}

/// `\n` -> `\r\n` without doubling existing `\r\n`.
fn to_crlf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Read a text file for editing, with a clear error for files that are not UTF-8 text.
fn read_text(path: &Path, shown: &str) -> R<String> {
    let bytes = fs::read(path).map_err(|_| WsError::NotFound(shown.into()))?;
    if bytes.contains(&0) {
        return Err(WsError::Other(format!("{shown} is a binary file and cannot be edited")));
    }
    String::from_utf8(bytes).map_err(|_| WsError::Other(format!("{shown} is not UTF-8 text, so it cannot be edited safely")))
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

    #[test]
    fn crlf_files_can_be_edited_with_lf_text_and_keep_crlf() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.rs"), "fn a() {\r\n    1\r\n}\r\n").unwrap();
        let w = Workspace::new(vec![d.path().into()]);
        let p = w.plan_edit("a.rs", "fn a() {\n    1\n}", "fn a() {\n    2\n}").unwrap();
        assert_eq!(p.new_content, "fn a() {\r\n    2\r\n}\r\n");
        let p2 = w.plan_write("a.rs", "x\ny\n").unwrap();
        assert_eq!(p2.new_content, "x\r\ny\r\n");
    }

    #[test]
    fn edits_with_wrong_indentation_still_apply_once() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.py"), "def f():\n    x = 1  \n    return x\n").unwrap();
        let w = Workspace::new(vec![d.path().into()]);
        let p = w.plan_edit("a.py", "x = 1\nreturn x", "x = 2\nreturn x * 2").unwrap();
        assert_eq!(p.new_content, "def f():\n    x = 2\n    return x * 2\n");
        fs::write(d.path().join("b.py"), "a\n  x\nb\n  x\n").unwrap();
        assert!(w.plan_edit("b.py", "x ", "y").is_err(), "two loose matches: refuse");
    }

    #[test]
    fn apply_refuses_when_the_file_changed_after_planning() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "one\n").unwrap();
        let w = Workspace::new(vec![d.path().into()]);
        let p = w.plan_edit("a.txt", "one", "two").unwrap();
        fs::write(d.path().join("a.txt"), "one\nuser work\n").unwrap();
        assert!(w.apply(&p).is_err());
        assert_eq!(fs::read_to_string(d.path().join("a.txt")).unwrap(), "one\nuser work\n");
        let p = w.plan_edit("a.txt", "user work", "ok").unwrap();
        w.apply(&p).unwrap();
    }

    #[test]
    fn non_utf8_files_get_a_clear_error() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("l.txt"), [0xE9u8, b'a']).unwrap();
        let w = Workspace::new(vec![d.path().into()]);
        let e = w.plan_edit("l.txt", "a", "b").unwrap_err().to_string();
        assert!(e.contains("UTF-8"), "{e}");
    }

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

    #[cfg(unix)]
    #[test]
    fn grep_does_not_read_a_file_link_that_points_outside_the_folder() {
        let out = tempfile::tempdir().unwrap();
        fs::write(out.path().join("secret.txt"), "CANARY outside secret\n").unwrap();
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "CANARY inside\n").unwrap();
        std::os::unix::fs::symlink(out.path().join("secret.txt"), d.path().join("link.txt")).unwrap();
        let w = Workspace::new(vec![d.path().to_path_buf()]);
        let hits = w.grep("CANARY");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].contains("a.txt") && !hits.iter().any(|h| h.contains("outside")));
        assert!(w.read_file("link.txt").is_err(), "reading through the link is refused too");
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

    #[test]
    fn the_project_map_shows_two_levels_and_summarises_deeper_folders() {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str| { let f = d.path().join(p); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, "x").unwrap(); };
        w("README.md"); w("src/main.rs"); w("src/ui/app.rs"); w("src/ui/view.rs"); w("node_modules/x/index.js"); w("target/debug/big");
        let ws = Workspace::new(vec![d.path().to_path_buf()]);
        let m = ws.project_map(120);
        assert!(m.contains("README.md") && m.contains("src/main.rs") && m.contains("src/ui/ (2 files)"), "{m}");
        assert!(!m.contains("node_modules") && !m.contains("target"), "build and dependency folders are skipped: {m}");
        assert!(ws.project_map(1).contains("more entries"), "long maps are cut with a hint");
    }
}
