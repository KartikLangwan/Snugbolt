//! Reads what a model file says about itself (its GGUF header): the architecture and whether its chat
//! template knows about tools. Only the header is read; tensors are never touched.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Meta {
    pub arch: Option<String>,
    /// The chat template mentions tools (so the model was trained to call them).
    pub tools: bool,
    /// The chat template reads a `reasoning_effort` setting (low / medium / high), like gpt-oss: the app then offers the choice.
    pub effort: bool,
    /// The chat template has a thinking switch or thinks by itself (`enable_thinking`, `<think>`, a reasoning channel): the app offers Thinking.
    pub thinks: bool,
}

fn rd<const N: usize, R: Read>(r: &mut R) -> Option<[u8; N]> { let mut b = [0u8; N]; r.read_exact(&mut b).ok()?; Some(b) }
fn u32_(r: &mut impl Read) -> Option<u32> { Some(u32::from_le_bytes(rd(r)?)) }
fn u64_(r: &mut impl Read) -> Option<u64> { Some(u64::from_le_bytes(rd(r)?)) }

fn string(r: &mut (impl Read + Seek), keep: usize) -> Option<String> {
    let n = u64_(r)? as usize;
    if n > 64 * 1024 * 1024 { return None; }
    let take = n.min(keep);
    let mut b = vec![0u8; take];
    r.read_exact(&mut b).ok()?;
    if n > take { r.seek(SeekFrom::Current((n - take) as i64)).ok()?; }
    Some(String::from_utf8_lossy(&b).into_owned())
}

fn fixed(t: u32) -> Option<u64> { Some(match t { 0 | 1 | 7 => 1, 2 | 3 => 2, 4..=6 => 4, 10..=12 => 8, _ => return None }) }

/// Skip one value of GGUF type `t`.
fn skip(r: &mut (impl Read + Seek), t: u32) -> Option<()> {
    if let Some(n) = fixed(t) { r.seek(SeekFrom::Current(n as i64)).ok()?; return Some(()); }
    match t {
        8 => { let n = u64_(r)?; r.seek(SeekFrom::Current(n as i64)).ok()?; Some(()) }
        9 => {
            let et = u32_(r)?;
            let count = u64_(r)?;
            if let Some(n) = fixed(et) { r.seek(SeekFrom::Current((n * count) as i64)).ok()?; return Some(()); }
            for _ in 0..count { skip(r, et)?; }
            Some(())
        }
        _ => None,
    }
}

pub fn parse(r: &mut (impl Read + Seek)) -> Option<Meta> {
    if &rd::<4, _>(r)? != b"GGUF" { return None; }
    let version = u32_(r)?;
    if !(2..=3).contains(&version) { return None; }
    let _tensors = u64_(r)?;
    let kvs = u64_(r)?;
    let mut meta = Meta::default();
    for _ in 0..kvs.min(100_000) {
        let key = string(r, 256)?;
        let t = u32_(r)?;
        match (key.as_str(), t) {
            ("general.architecture", 8) => meta.arch = Some(string(r, 64)?),
            ("tokenizer.chat_template", 8) => { let tpl = string(r, 256 * 1024)?.to_lowercase(); meta.tools = tpl.contains("tools") || tpl.contains("tool_call") || tpl.contains("<tool"); meta.effort = tpl.contains("reasoning_effort"); meta.thinks = meta.effort || tpl.contains("enable_thinking") || tpl.contains("<think>") || tpl.contains("reasoning_content") || tpl.contains("thinking"); }
            _ => skip(r, t)?,
        }
    }
    Some(meta)
}

type CacheKey = (String, u64, u64);
static CACHE: Mutex<Option<HashMap<CacheKey, Option<Meta>>>> = Mutex::new(None);

/// Header facts of a model file (cached by path, size and modification time).
pub fn read_meta(path: &Path) -> Option<Meta> {
    let md = std::fs::metadata(path).ok()?;
    let key = (path.display().to_string(), md.len(), md.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0));
    if let Some(v) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(&key) { return v.clone(); }
    let m = File::open(path).ok().and_then(|f| parse(&mut BufReader::new(f)));
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, m.clone());
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn s(out: &mut Vec<u8>, v: &str) { out.extend((v.len() as u64).to_le_bytes()); out.extend(v.as_bytes()); }
    fn file(template: &str) -> Vec<u8> {
        let mut o = b"GGUF".to_vec();
        o.extend(3u32.to_le_bytes()); o.extend(0u64.to_le_bytes()); o.extend(4u64.to_le_bytes());
        s(&mut o, "general.architecture"); o.extend(8u32.to_le_bytes()); s(&mut o, "qwen35");
        s(&mut o, "general.file_type"); o.extend(4u32.to_le_bytes()); o.extend(15u32.to_le_bytes());
        s(&mut o, "tokenizer.ggml.tokens"); o.extend(9u32.to_le_bytes()); o.extend(8u32.to_le_bytes()); o.extend(3u64.to_le_bytes()); for w in ["a", "bb", "ccc"] { s(&mut o, w); }
        s(&mut o, "tokenizer.chat_template"); o.extend(8u32.to_le_bytes()); s(&mut o, template);
        o
    }

    #[test]
    fn reads_architecture_and_tool_support_skipping_arrays() {
        let m = parse(&mut Cursor::new(file("{% if tools %}<tool_call>{% endif %}"))).unwrap();
        assert_eq!((m.arch.as_deref(), m.tools), (Some("qwen35"), true));
        let m = parse(&mut Cursor::new(file("{{ messages }}"))).unwrap();
        assert!(!m.tools && !m.effort && !m.thinks);
        let q = parse(&mut Cursor::new(file("{% if enable_thinking %}<think>{% endif %}{% if tools %}x{% endif %}"))).unwrap();
        assert!(q.thinks && !q.effort, "a thinking switch without an effort setting");
        let e = parse(&mut Cursor::new(file("{{ reasoning_effort | default(\"medium\") }} {% if tools %}x{% endif %}"))).unwrap();
        assert!(e.effort && e.tools, "a template with reasoning_effort offers the effort choice");
    }

    #[test]
    fn rubbish_is_not_a_model() {
        assert!(parse(&mut Cursor::new(b"not a model file at all".to_vec())).is_none());
        assert!(parse(&mut Cursor::new(file("x")[..30].to_vec())).is_none(), "a cut-off header gives None, not a panic");
    }
}
