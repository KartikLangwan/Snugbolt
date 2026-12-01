//! Local chat storage in SQLite. Chats never leave the PC.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("chat not found")]
    NotFound,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    pub mode: String,
    pub updated_at: i64,
    #[serde(default)]
    pub pinned: bool,
    /// Code mode: the project folder this session works in ("" = chat, or a session from before projects).
    #[serde(default)]
    pub project: String,
}

/// One search result: a chat whose title or text matches.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchHit {
    pub chat_id: i64,
    pub title: String,
    pub mode: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Message {
    pub id: i64,
    pub chat_id: i64,
    /// "user" | "assistant" | "tool"
    pub role: String,
    pub content: String,
    /// "local" | "cloud" (assistant messages), so the badge is always truthful.
    pub origin: String,
    pub created_at: i64,
}

pub struct Store {
    conn: Connection,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS chats(
  id INTEGER PRIMARY KEY, title TEXT NOT NULL, mode TEXT NOT NULL DEFAULT 'chat', updated_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS messages(
  id INTEGER PRIMARY KEY, chat_id INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  role TEXT NOT NULL, content TEXT NOT NULL, origin TEXT NOT NULL DEFAULT 'local', created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS idx_messages_chat ON messages(chat_id, id);
";

impl Store {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self, StoreError> {
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
        conn.execute_batch(SCHEMA)?;
        // Older databases have no `pinned` column: add it without touching existing chats.
        let has_pinned: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('chats') WHERE name='pinned'", [], |r| r.get(0))?;
        if has_pinned == 0 {
            conn.execute_batch("ALTER TABLE chats ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;")?;
        }
        // Older databases have no `project` column (Code sessions were not tied to a folder).
        let has_project: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('chats') WHERE name='project'", [], |r| r.get(0))?;
        if has_project == 0 {
            conn.execute_batch("ALTER TABLE chats ADD COLUMN project TEXT NOT NULL DEFAULT '';")?;
        }
        Ok(Self { conn })
    }

    pub fn create_chat(&self, title: &str, mode: &str, now: i64) -> Result<Chat, StoreError> {
        self.create_chat_in(title, mode, "", now)
    }

    /// A new chat; for a Code session `project` is the folder it works in.
    pub fn create_chat_in(&self, title: &str, mode: &str, project: &str, now: i64) -> Result<Chat, StoreError> {
        self.conn.execute("INSERT INTO chats(title,mode,updated_at,project) VALUES(?1,?2,?3,?4)", params![title, mode, now, project])?;
        Ok(Chat { id: self.conn.last_insert_rowid(), title: title.into(), mode: mode.into(), updated_at: now, pinned: false, project: project.into() })
    }

    pub fn list_chats(&self) -> Result<Vec<Chat>, StoreError> {
        let mut st = self.conn.prepare("SELECT id,title,mode,updated_at,pinned,project FROM chats ORDER BY pinned DESC, updated_at DESC, id DESC")?;
        let rows = st.query_map([], |r| Ok(Chat { id: r.get(0)?, title: r.get(1)?, mode: r.get(2)?, updated_at: r.get(3)?, pinned: r.get::<_, i64>(4)? != 0, project: r.get(5)? }))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The project folder of a Code session ("" when it has none).
    pub fn chat_project(&self, id: i64) -> Result<String, StoreError> {
        self.conn.query_row("SELECT project FROM chats WHERE id=?1", params![id], |r| r.get(0)).map_err(|e| match e { rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound, e => e.into() })
    }

    pub fn rename_chat(&self, id: i64, title: &str) -> Result<(), StoreError> {
        let n = self.conn.execute("UPDATE chats SET title=?2 WHERE id=?1", params![id, title])?;
        if n == 0 { Err(StoreError::NotFound) } else { Ok(()) }
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) -> Result<(), StoreError> {
        let n = self.conn.execute("UPDATE chats SET pinned=?2 WHERE id=?1", params![id, pinned as i64])?;
        if n == 0 { Err(StoreError::NotFound) } else { Ok(()) }
    }

    /// Edit and resend: drop this message and everything after it.
    pub fn delete_from(&self, chat_id: i64, message_id: i64) -> Result<usize, StoreError> {
        // A summary that only covers messages before the edited one stays valid: keep it (compacting again is slow).
        Ok(self.conn.execute(
            "DELETE FROM messages WHERE chat_id=?1 AND id>=?2 AND NOT (role='summary' AND COALESCE(json_extract(content,'$.upto'), ?2) < ?2)",
            params![chat_id, message_id],
        )?)
    }

    /// Search chat titles and message text (what people and the assistant wrote, not tool output).
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, StoreError> {
        let q = query.trim().to_lowercase();
        if q.chars().count() < 2 {
            return Ok(vec![]);
        }
        let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let mut hits: Vec<SearchHit> = Vec::new();
        let mut st = self.conn.prepare("SELECT id,title,mode FROM chats WHERE lower(title) LIKE ?1 ESCAPE '\\' ORDER BY updated_at DESC LIMIT ?2")?;
        for r in st.query_map(params![like, limit as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))? {
            let (chat_id, title, mode) = r?;
            hits.push(SearchHit { chat_id, snippet: title.clone(), title, mode });
        }
        let mut st = self.conn.prepare(
            "SELECT c.id,c.title,c.mode,m.content FROM messages m JOIN chats c ON c.id=m.chat_id WHERE m.role IN ('user','assistant') AND lower(m.content) LIKE ?1 ESCAPE '\\' ORDER BY m.id DESC LIMIT 300",
        )?;
        for r in st.query_map(params![like], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))? {
            let (chat_id, title, mode, content) = r?;
            if hits.len() >= limit || hits.iter().any(|h| h.chat_id == chat_id) {
                continue;
            }
            hits.push(SearchHit { chat_id, title, mode, snippet: snippet_around(&content, &q) });
        }
        hits.truncate(limit);
        Ok(hits)
    }

    pub fn delete_chat(&self, id: i64) -> Result<(), StoreError> {
        let n = self.conn.execute("DELETE FROM chats WHERE id=?1", params![id])?;
        if n == 0 { Err(StoreError::NotFound) } else { Ok(()) }
    }

    pub fn add_message(&self, chat_id: i64, role: &str, content: &str, origin: &str, now: i64) -> Result<Message, StoreError> {
        let exists: i64 = self.conn.query_row("SELECT COUNT(*) FROM chats WHERE id=?1", params![chat_id], |r| r.get(0))?;
        if exists == 0 {
            return Err(StoreError::NotFound);
        }
        self.conn.execute(
            "INSERT INTO messages(chat_id,role,content,origin,created_at) VALUES(?1,?2,?3,?4,?5)",
            params![chat_id, role, content, origin, now],
        )?;
        self.conn.execute("UPDATE chats SET updated_at=?2 WHERE id=?1", params![chat_id, now])?;
        Ok(Message { id: self.conn.last_insert_rowid(), chat_id, role: role.into(), content: content.into(), origin: origin.into(), created_at: now })
    }

    pub fn update_message(&self, id: i64, content: &str) -> Result<(), StoreError> {
        let n = self.conn.execute("UPDATE messages SET content=?2 WHERE id=?1", params![id, content])?;
        if n == 0 { Err(StoreError::NotFound) } else { Ok(()) }
    }

    /// Regenerate: drop everything after the last user message (old answer, tool cards, sources).
    pub fn delete_after_last_user(&self, chat_id: i64) -> Result<usize, StoreError> {
        let n = self.conn.execute(
            // Summaries written while answering (automatic compaction) cover only earlier messages: they are kept.
            "DELETE FROM messages WHERE chat_id=?1 AND role<>'summary' AND id > COALESCE((SELECT MAX(id) FROM messages WHERE chat_id=?1 AND role='user'), 0)",
            params![chat_id],
        )?;
        Ok(n)
    }

    pub fn messages(&self, chat_id: i64) -> Result<Vec<Message>, StoreError> {
        let mut st = self.conn.prepare("SELECT id,chat_id,role,content,origin,created_at FROM messages WHERE chat_id=?1 ORDER BY id")?;
        let rows = st.query_map(params![chat_id], |r| {
            Ok(Message { id: r.get(0)?, chat_id: r.get(1)?, role: r.get(2)?, content: r.get(3)?, origin: r.get(4)?, created_at: r.get(5)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Add a whole chat from a backup in one transaction (new ids; timestamps kept). Returns the new chat id.
    pub fn import_chat(&mut self, title: &str, mode: &str, pinned: bool, updated_at: i64, msgs: &[(String, String, String, i64)]) -> Result<i64, StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute("INSERT INTO chats(title,mode,updated_at,pinned) VALUES(?1,?2,?3,?4)", params![title, mode, updated_at, pinned as i64])?;
        let id = tx.last_insert_rowid();
        for (role, content, origin, at) in msgs {
            tx.execute("INSERT INTO messages(chat_id,role,content,origin,created_at) VALUES(?1,?2,?3,?4,?5)", params![id, role, content, origin, at])?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// "Clear all data" button in Settings > Privacy.
    pub fn clear_all(&self) -> Result<(), StoreError> {
        self.conn.execute_batch("DELETE FROM messages; DELETE FROM chats;")?;
        Ok(())
    }
}

/// About 70 characters of context around the first match, on one line.
fn snippet_around(text: &str, q: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    let lower: Vec<char> = flat.to_lowercase().chars().collect();
    let qc: Vec<char> = q.chars().collect();
    let pos = (0..lower.len().saturating_sub(qc.len().saturating_sub(1))).find(|&i| lower[i..].starts_with(&qc)).unwrap_or(0);
    let start = pos.saturating_sub(25);
    let end = (pos + qc.len() + 45).min(chars.len());
    let mut out: String = chars[start.min(chars.len())..end].iter().collect();
    if start > 0 { out.insert(0, '…'); }
    if end < chars.len() { out.push('…'); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_keeps_messages_and_times() {
        let mut s = Store::open_in_memory().unwrap();
        let id = s.import_chat("Old", "code", true, 50, &[("user".into(), "hi".into(), "local".into(), 10), ("assistant".into(), "yo".into(), "cloud:X".into(), 11)]).unwrap();
        let c = &s.list_chats().unwrap()[0];
        assert_eq!((c.id, c.title.as_str(), c.mode.as_str(), c.pinned, c.updated_at), (id, "Old", "code", true, 50));
        let m = s.messages(id).unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!((m[1].origin.as_str(), m[1].created_at), ("cloud:X", 11));
    }

    #[test]
    fn chat_roundtrip_and_ordering() {
        let s = Store::open_in_memory().unwrap();
        let a = s.create_chat("First", "chat", 100).unwrap();
        let b = s.create_chat("Second", "code", 200).unwrap();
        s.add_message(a.id, "user", "hi", "local", 300).unwrap();
        s.add_message(a.id, "assistant", "hello", "local", 301).unwrap();
        let chats = s.list_chats().unwrap();
        assert_eq!(chats[0].id, a.id, "most recently updated chat first");
        assert_eq!(chats[1].id, b.id);
        let msgs = s.messages(a.id).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[1].origin, "local");
    }

    #[test]
    fn delete_cascades_and_errors_on_missing() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_chat("x", "chat", 1).unwrap();
        assert_eq!(s.chat_project(c.id).unwrap(), "");
        let code = s.create_chat_in("fix it", "code", "/work/app", 2).unwrap();
        assert_eq!(s.chat_project(code.id).unwrap(), "/work/app");
        assert_eq!(s.list_chats().unwrap().iter().find(|x| x.id == code.id).unwrap().project, "/work/app");
        s.add_message(c.id, "user", "m", "local", 2).unwrap();
        s.delete_chat(c.id).unwrap();
        assert!(s.messages(c.id).unwrap().is_empty());
        assert!(matches!(s.delete_chat(c.id), Err(StoreError::NotFound)));
        assert!(matches!(s.add_message(999, "user", "m", "local", 3), Err(StoreError::NotFound)));
    }

    #[test]
    fn rename_and_clear_all() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_chat("old", "chat", 1).unwrap();
        s.rename_chat(c.id, "new").unwrap();
        assert_eq!(s.list_chats().unwrap()[0].title, "new");
        s.clear_all().unwrap();
        assert!(s.list_chats().unwrap().is_empty());
    }

    #[test]
    fn update_message_changes_content() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_chat("x", "code", 1).unwrap();
        let m = s.add_message(c.id, "tool", "{\"status\":\"running\"}", "local", 2).unwrap();
        s.update_message(m.id, "{\"status\":\"done\"}").unwrap();
        assert!(s.messages(c.id).unwrap()[0].content.contains("done"));
        assert!(matches!(s.update_message(999, "x"), Err(StoreError::NotFound)));
    }

    #[test]
    fn regenerate_removes_only_what_follows_the_last_user_message() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_chat("x", "code", 1).unwrap();
        s.add_message(c.id, "user", "q1", "local", 2).unwrap();
        s.add_message(c.id, "assistant", "a1", "local", 3).unwrap();
        s.add_message(c.id, "user", "q2", "local", 4).unwrap();
        s.add_message(c.id, "tool", "{}", "local", 5).unwrap();
        s.add_message(c.id, "assistant", "a2", "local", 6).unwrap();
        assert_eq!(s.delete_after_last_user(c.id).unwrap(), 2);
        let left: Vec<String> = s.messages(c.id).unwrap().into_iter().map(|m| m.content).collect();
        assert_eq!(left, vec!["q1", "a1", "q2"]);
        assert_eq!(s.delete_after_last_user(c.id).unwrap(), 0, "idempotent");
    }

    #[test]
    fn pinned_chats_come_first_and_pinning_is_reversible() {
        let s = Store::open_in_memory().unwrap();
        let a = s.create_chat("old", "chat", 1).unwrap();
        let b = s.create_chat("new", "chat", 9).unwrap();
        assert_eq!(s.list_chats().unwrap()[0].id, b.id);
        s.set_pinned(a.id, true).unwrap();
        let l = s.list_chats().unwrap();
        assert_eq!((l[0].id, l[0].pinned, l[1].pinned), (a.id, true, false));
        s.set_pinned(a.id, false).unwrap();
        assert_eq!(s.list_chats().unwrap()[0].id, b.id);
        assert!(matches!(s.set_pinned(99, true), Err(StoreError::NotFound)));
    }

    #[test]
    fn an_old_database_without_the_pinned_column_is_upgraded_in_place() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("old.db");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch("CREATE TABLE chats(id INTEGER PRIMARY KEY, title TEXT NOT NULL, mode TEXT NOT NULL DEFAULT 'chat', updated_at INTEGER NOT NULL); INSERT INTO chats(title,mode,updated_at) VALUES('legacy','chat',5);").unwrap();
        }
        let s = Store::open(&p).unwrap();
        let l = s.list_chats().unwrap();
        assert_eq!((l[0].title.as_str(), l[0].pinned, l[0].project.as_str()), ("legacy", false, ""));
        s.set_pinned(l[0].id, true).unwrap();
        assert!(Store::open(&p).unwrap().list_chats().unwrap()[0].pinned, "opening twice is fine");
    }

    #[test]
    fn edit_and_resend_deletes_from_a_message_onward() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_chat("x", "chat", 1).unwrap();
        s.add_message(c.id, "user", "q1", "local", 2).unwrap();
        s.add_message(c.id, "assistant", "a1", "local", 3).unwrap();
        let q2 = s.add_message(c.id, "user", "q2", "local", 4).unwrap();
        s.add_message(c.id, "assistant", "a2", "local", 5).unwrap();
        assert_eq!(s.delete_from(c.id, q2.id).unwrap(), 2);
        assert_eq!(s.messages(c.id).unwrap().len(), 2);
    }

    #[test]
    fn retry_and_edit_keep_a_summary_of_earlier_messages() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_chat("t", "chat", 1).unwrap();
        let u1 = s.add_message(c.id, "user", "one", "local", 1).unwrap();
        let a1 = s.add_message(c.id, "assistant", "ans1", "local", 2).unwrap();
        let u2 = s.add_message(c.id, "user", "two", "local", 3).unwrap();
        // automatic compaction while answering u2: covers up to a1, stored after u2
        s.add_message(c.id, "summary", &format!("{{\"upto\":{},\"text\":\"Goal: x\"}}", a1.id), "local", 4).unwrap();
        s.add_message(c.id, "assistant", "ans2", "local", 5).unwrap();
        s.delete_after_last_user(c.id).unwrap();
        let roles: Vec<String> = s.messages(c.id).unwrap().into_iter().map(|m| m.role).collect();
        assert_eq!(roles, ["user", "assistant", "user", "summary"], "retry drops the answer, not the summary");
        // editing u2 keeps it too (it covers only messages before u2)...
        s.delete_from(c.id, u2.id).unwrap();
        assert_eq!(s.messages(c.id).unwrap().iter().filter(|m| m.role == "summary").count(), 1);
        // ...but editing u1 removes it (it covered u1)
        s.delete_from(c.id, u1.id).unwrap();
        assert!(s.messages(c.id).unwrap().is_empty());
    }

    #[test]
    fn search_finds_titles_and_text_with_snippets_and_treats_wildcards_literally() {
        let s = Store::open_in_memory().unwrap();
        let a = s.create_chat("Rust ownership help", "chat", 1).unwrap();
        let b = s.create_chat("Dinner ideas", "chat", 2).unwrap();
        s.add_message(a.id, "user", "How do borrows work in Rust?", "local", 3).unwrap();
        s.add_message(b.id, "assistant", "Try a 100% vegetarian lasagna with spinach and ricotta for dinner tonight.", "local", 4).unwrap();
        s.add_message(b.id, "tool", "{\"output\":\"borrows secret\"}", "local", 5).unwrap();
        let hits = s.search("borrow", 10).unwrap();
        assert_eq!(hits.len(), 1, "tool output is not searched: {hits:?}");
        assert_eq!(hits[0].chat_id, a.id);
        assert!(hits[0].snippet.to_lowercase().contains("borrows"));
        let t = s.search("dinner", 10).unwrap();
        assert_eq!(t[0].chat_id, b.id, "title match");
        assert_eq!(s.search("100%", 10).unwrap().len(), 1, "% is literal");
        assert!(s.search("%", 10).unwrap().is_empty(), "a lone wildcard matches nothing");
        assert!(s.search("a", 10).unwrap().is_empty(), "queries under 2 characters are ignored");
        assert!(s.search("zzzz", 10).unwrap().is_empty());
        assert!(snippet_around("one two three four five six seven eight nine ten eleven twelve thirteen fourteen", "ten").contains("ten"));
    }

    #[test]
    fn persists_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("chats.db");
        { let s = Store::open(&p).unwrap(); s.create_chat("kept", "chat", 5).unwrap(); }
        let s = Store::open(&p).unwrap();
        assert_eq!(s.list_chats().unwrap()[0].title, "kept");
    }
}
