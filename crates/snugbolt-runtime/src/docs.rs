//! Read the text of documents people attach: PDF, Word (.docx), PowerPoint (.pptx) and Excel (.xlsx).
//! Office files are zip archives of XML, read with the zip crate that is already in the app; PDFs use
//! `pdf-extract`. Everything is capped so a huge file cannot use up memory or the model's context.

use std::io::Read;
use std::path::Path;

const MAX_FILE_BYTES: u64 = 40 * 1024 * 1024;
const MAX_XML_BYTES: u64 = 30 * 1024 * 1024;

pub fn is_document(ext: &str) -> bool {
    matches!(ext, "pdf" | "docx" | "pptx" | "xlsx")
}

pub fn extract_text(path: &Path) -> Result<String, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let size = std::fs::metadata(path).map_err(|_| "Cannot open the file.".to_string())?.len();
    if size > MAX_FILE_BYTES {
        return Err("That file is too large (over 40 MB).".into());
    }
    let bytes = std::fs::read(path).map_err(|_| "Cannot open the file.".to_string())?;
    let text = match ext.as_str() {
        "pdf" => pdf_text(&bytes)?,
        "docx" => docx_text(&bytes)?,
        "pptx" => pptx_text(&bytes)?,
        "xlsx" => xlsx_text(&bytes)?,
        _ => return Err("Unsupported document type.".into()),
    };
    let text = tidy(&text);
    if text.trim().is_empty() {
        return Err(if ext == "pdf" { "No text found in this PDF. It may be a scan (pictures of pages), which needs OCR.".into() } else { "No text found in this file.".into() });
    }
    Ok(text)
}

/// Collapse runs of blank lines and trailing spaces.
fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank = 0;
    for line in s.replace('\r', "").lines() {
        let l = line.trim_end();
        if l.trim().is_empty() {
            blank += 1;
            if blank <= 1 && !out.is_empty() { out.push('\n'); }
        } else {
            blank = 0;
            out.push_str(l);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

fn pdf_text(bytes: &[u8]) -> Result<String, String> {
    // PDF parsers can panic on odd files; that must not take the app down.
    let data = bytes.to_vec();
    std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&data))
        .map_err(|_| "This PDF could not be read.".to_string())?
        .map_err(|e| format!("This PDF could not be read ({e})."))
}

fn read_entry(z: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Result<String, String> {
    let f = z.by_name(name).map_err(|_| format!("{name} is missing: not a valid Office file."))?;
    let mut s = String::new();
    f.take(MAX_XML_BYTES).read_to_string(&mut s).map_err(|_| "The file could not be read.".to_string())?;
    Ok(s)
}

fn open_zip(bytes: &[u8]) -> Result<zip::ZipArchive<std::io::Cursor<&[u8]>>, String> {
    zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "This is not a valid Office file (it may be an old .doc/.xls/.ppt, or password protected).".to_string())
}

fn docx_text(bytes: &[u8]) -> Result<String, String> {
    let mut z = open_zip(bytes)?;
    Ok(xml_text(&read_entry(&mut z, "word/document.xml")?, "w:p", "w:t", true))
}

fn pptx_text(bytes: &[u8]) -> Result<String, String> {
    let mut z = open_zip(bytes)?;
    let mut slides: Vec<(u32, String)> = z.file_names().filter_map(|n| n.strip_prefix("ppt/slides/slide").and_then(|r| r.strip_suffix(".xml")).and_then(|n| n.parse::<u32>().ok()).map(|i| (i, n.to_string()))).collect();
    slides.sort();
    let mut out = String::new();
    for (i, name) in slides {
        out.push_str(&format!("--- Slide {i} ---\n"));
        out.push_str(&xml_text(&read_entry(&mut z, &name)?, "a:p", "a:t", false));
        out.push('\n');
    }
    Ok(out)
}

fn xlsx_text(bytes: &[u8]) -> Result<String, String> {
    let mut z = open_zip(bytes)?;
    // Cells hold text through a shared-strings table.
    let shared: Vec<String> = match read_entry(&mut z, "xl/sharedStrings.xml") {
        Ok(x) => split_tag(&x, "si").iter().map(|si| collect_tag(si, "t")).collect(),
        Err(_) => vec![],
    };
    let mut sheets: Vec<(u32, String)> = z.file_names().filter_map(|n| n.strip_prefix("xl/worksheets/sheet").and_then(|r| r.strip_suffix(".xml")).and_then(|n| n.parse::<u32>().ok()).map(|i| (i, n.to_string()))).collect();
    sheets.sort();
    let mut out = String::new();
    for (i, name) in sheets {
        out.push_str(&format!("--- Sheet {i} ---\n"));
        let xml = read_entry(&mut z, &name)?;
        for row in split_tag(&xml, "row") {
            let cells: Vec<String> = split_tag(&row, "c")
                .iter()
                .map(|c| {
                    let is_shared = c.starts_with(' ') && c.contains("t=\"s\"") || c.contains(" t=\"s\"");
                    let v = collect_tag(c, "v");
                    if is_shared { v.trim().parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default() } else if v.is_empty() { collect_tag(c, "t") } else { v }
                })
                .collect();
            if cells.iter().any(|c| !c.is_empty()) {
                out.push_str(&cells.join("\t"));
                out.push('\n');
            }
        }
    }
    Ok(out)
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Contents (attributes + inner xml) of every `<tag ...>...</tag>` in `xml`. Self-closing tags give "".
fn split_tag(xml: &str, tag: &str) -> Vec<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        // `<c` must not match `<cols`: the next char has to end the tag name.
        match after.chars().next() {
            Some(c) if c == ' ' || c == '>' || c == '/' => {}
            _ => { rest = after; continue; }
        }
        let Some(gt) = after.find('>') else { break };
        if after[..gt].ends_with('/') {
            out.push(after[..gt].to_string());
            rest = &after[gt + 1..];
            continue;
        }
        match after.find(&close) {
            Some(j) => { out.push(after[..j].to_string()); rest = &after[j + close.len()..]; }
            None => break,
        }
    }
    out
}

fn collect_tag(xml: &str, tag: &str) -> String {
    split_tag(xml, tag).iter().map(|c| unescape(c.split_once('>').map(|x| x.1).unwrap_or(""))).collect::<Vec<_>>().join("")
}

/// Text of paragraphs: every `text_tag` inside each `para_tag`, tabs and line breaks kept.
fn xml_text(xml: &str, para_tag: &str, text_tag: &str, tabs: bool) -> String {
    let mut out = String::new();
    for p in split_tag(xml, para_tag) {
        let mut line = String::new();
        let mut rest = p.as_str();
        // Walk the paragraph so tabs and breaks land between the runs of text.
        loop {
            let t = rest.find(&format!("<{text_tag}")).filter(|&i| matches!(rest[i + text_tag.len() + 1..].chars().next(), Some(' ' | '>' | '/')));
            let tab = if tabs { rest.find("<w:tab/>") } else { None };
            let br = rest.find("<w:br/>").or_else(|| rest.find("<a:br/>"));
            let next = [t, tab, br].into_iter().flatten().min();
            let Some(n) = next else { break };
            if Some(n) == tab { line.push('\t'); rest = &rest[n + 8..]; }
            else if Some(n) == br { line.push('\n'); rest = &rest[n + 7..]; }
            else {
                let after = &rest[n..];
                let Some(gt) = after.find('>') else { break };
                if after[..gt].ends_with('/') { rest = &after[gt + 1..]; continue; }
                let close = format!("</{text_tag}>");
                let end = after.find(&close).unwrap_or(after.len());
                line.push_str(&unescape(&after[gt + 1..end]));
                rest = &after[(end + close.len()).min(after.len())..];
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            for (n, c) in files {
                w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
                w.write_all(c.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        buf
    }

    #[test]
    fn docx_paragraphs_runs_tabs_and_entities() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Hello </w:t></w:r><w:r><w:t xml:space="preserve">world</w:t></w:r></w:p><w:p><w:r><w:t>A</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>B &amp; C</w:t></w:r></w:p><w:p/><w:p><w:r><w:t>Last</w:t></w:r></w:p></w:body></w:document>"#;
        let t = docx_text(&zip_of(&[("word/document.xml", xml)])).unwrap();
        assert_eq!(tidy(&t), "Hello world\nA\tB & C\n\nLast");
    }

    #[test]
    fn pptx_slides_in_numeric_order() {
        let s = |t: &str| format!("<p:sld><a:p><a:r><a:t>{t}</a:t></a:r></a:p></p:sld>");
        let t = pptx_text(&zip_of(&[("ppt/slides/slide10.xml", &s("Ten")), ("ppt/slides/slide2.xml", &s("Two")), ("ppt/slides/slide1.xml", &s("One"))])).unwrap();
        let (a, b, c) = (t.find("One").unwrap(), t.find("Two").unwrap(), t.find("Ten").unwrap());
        assert!(a < b && b < c, "{t}");
        assert!(t.contains("--- Slide 2 ---"));
    }

    #[test]
    fn xlsx_reads_shared_strings_and_numbers() {
        let shared = r#"<sst><si><t>Name</t></si><si><t>Alice</t></si></sst>"#;
        let sheet = r#"<worksheet><cols><col min="1"/></cols><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><v>Score</v></c></row><row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2"><v>42</v></c></row></sheetData></worksheet>"#;
        let t = xlsx_text(&zip_of(&[("xl/sharedStrings.xml", shared), ("xl/worksheets/sheet1.xml", sheet)])).unwrap();
        assert!(t.contains("Name\tScore") && t.contains("Alice\t42"), "{t}");
    }

    #[test]
    fn broken_files_give_errors_not_panics() {
        assert!(docx_text(b"not a zip").is_err());
        assert!(pdf_text(b"%PDF-1.4 garbage").is_err());
        assert!(pdf_text(b"").is_err());
        assert!(docx_text(&zip_of(&[("other.xml", "x")])).is_err());
    }

    /// A small valid PDF with one line of text, built by hand with real byte offsets.
    fn tiny_pdf(text: &str) -> Vec<u8> {
        let content = format!("BT /F1 18 Tf 72 720 Td ({text}) Tj ET");
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
        for o in offs { out.extend(format!("{o:010} 00000 n \n").bytes()); }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
        out
    }

    #[test]
    fn pdf_text_is_extracted() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.pdf");
        std::fs::write(&p, tiny_pdf("Quarterly report for Snugbolt")).unwrap();
        let t = extract_text(&p).unwrap();
        assert!(t.contains("Quarterly report for Snugbolt"), "got: {t:?}");
    }

    #[test]
    fn extract_text_by_extension_and_empty_file_message() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.docx");
        std::fs::write(&p, zip_of(&[("word/document.xml", "<w:document><w:p/></w:document>")])).unwrap();
        assert!(extract_text(&p).unwrap_err().contains("No text found"));
        let q = d.path().join("a.xyz");
        std::fs::write(&q, b"x").unwrap();
        assert!(extract_text(&q).is_err());
        assert!(is_document("pdf") && !is_document("txt"));
    }
}
