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
        Ok(Self { conn })
    }

    pub fn create_chat(&self, title: &str, mode: &str, now: i64) -> Result<Chat, StoreError> {
        self.conn.execute("INSERT INTO chats(title,mode,updated_at) VALUES(?1,?2,?3)", params![title, mode, now])?;
        Ok(Chat { id: self.conn.last_insert_rowid(), title: title.into(), mode: mode.into(), updated_at: now })
    }

    pub fn list_chats(&self) -> Result<Vec<Chat>, StoreError> {
        let mut st = self.conn.prepare("SELECT id,title,mode,updated_at FROM chats ORDER BY updated_at DESC, id DESC")?;
        let rows = st.query_map([], |r| Ok(Chat { id: r.get(0)?, title: r.get(1)?, mode: r.get(2)?, updated_at: r.get(3)? }))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn rename_chat(&self, id: i64, title: &str) -> Result<(), StoreError> {
        let n = self.conn.execute("UPDATE chats SET title=?2 WHERE id=?1", params![id, title])?;
        if n == 0 { Err(StoreError::NotFound) } else { Ok(()) }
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
            "DELETE FROM messages WHERE chat_id=?1 AND id > COALESCE((SELECT MAX(id) FROM messages WHERE chat_id=?1 AND role='user'), 0)",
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

    /// "Clear all data" button in Settings > Privacy.
    pub fn clear_all(&self) -> Result<(), StoreError> {
        self.conn.execute_batch("DELETE FROM messages; DELETE FROM chats;")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn persists_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("chats.db");
        { let s = Store::open(&p).unwrap(); s.create_chat("kept", "chat", 5).unwrap(); }
        let s = Store::open(&p).unwrap();
        assert_eq!(s.list_chats().unwrap()[0].title, "kept");
    }
}
