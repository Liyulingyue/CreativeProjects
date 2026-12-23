use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_DOCUMENT_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_EXTRACTED_CHARS: usize = 400_000;

pub fn is_document(path: &Path) -> bool {
    matches!(
        crate::util::extension(path).as_str(),
        ".pdf" | ".docx" | ".xlsx" | ".pptx"
    )
}

pub fn extract_text(path: &Path) -> Result<String, String> {
    let meta = path
        .metadata()
        .map_err(|e| format!("读不了这个文件：{e}"))?;
    if meta.len() > MAX_DOCUMENT_BYTES {
        return Err("文件太大，无法抽取文本".into());
    }
    let ext = crate::util::extension(path);
    // A parser that trips over a malformed file panics: pdf-extract
    // does it on a broken PDF, for one.  The panic is caught here so
    // that one bad file is skipped instead of taking the service
    // down with it.
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match ext.as_str() {
        ".pdf" => extract_pdf(path),
        ".docx" => extract_docx(path),
        ".xlsx" => extract_xlsx(path).map(|(text, _)| text),
        ".pptx" => extract_pptx(path),
        _ => Err("这个格式不支持文本抽取".into()),
    }));
    let text = match outcome {
        Ok(result) => result?,
        Err(_) => {
            tracing::warn!(
                "文档解析时内部出错，已跳过这个文件：{}",
                path.display()
            );
            return Err("解析这个文件时出了内部错误（文件可能已损坏），已跳过".into());
        }
    };
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("文件里没有可提取的文字".into());
    }
    Ok(if text.chars().count() > MAX_EXTRACTED_CHARS {
        text.chars().take(MAX_EXTRACTED_CHARS).collect()
    } else {
        text
    })
}

fn pdftotext_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(bin) = std::env::var("PDFTOTEXT_BIN") {
        if !bin.trim().is_empty() {
            out.push(PathBuf::from(bin));
        }
    }
    out.push(PathBuf::from("pdftotext"));
    // Git Bash's PATH contains POSIX entries that a native Windows
    // process cannot use, so `where` is asked for the real locations.
    #[cfg(windows)]
    {
        if let Ok(output) = std::process::Command::new("where")
            .arg("pdftotext")
            .output()
        {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let line = line.trim();
                if !line.is_empty() {
                    out.push(PathBuf::from(line));
                }
            }
        }
        out.push(PathBuf::from(
            r"C:\Program Files\Git\mingw64\bin\pdftotext.exe",
        ));
    }
    #[cfg(not(windows))]
    {
        if let Ok(output) = std::process::Command::new("which")
            .arg("pdftotext")
            .output()
        {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let line = line.trim();
                if !line.is_empty() {
                    out.push(PathBuf::from(line));
                }
            }
        }
    }
    out
}

fn extract_pdf(path: &Path) -> Result<String, String> {
    // poppler first: it handles CJK encodings (GBK/GB18030, CID fonts)
    // far better than the pure-Rust extractor. It is an optional
    // external program, never linked into this binary.
    for bin in pdftotext_candidates() {
        if let Ok(output) = std::process::Command::new(&bin)
            .arg("-layout")
            .arg("-enc")
            .arg("UTF-8")
            .arg(path)
            .arg("-")
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).to_string();
                if !text.trim().is_empty() {
                    return Ok(text);
                }
            }
        }
    }
    // Pure-Rust fallback for machines without poppler.
    if let Ok(text) = pdf_extract::extract_text(path) {
        if !text.trim().is_empty() {
            return Ok(text);
        }
    }
    Err("PDF 解析失败：文件可能已加密，或服务端没有 pdftotext".into())
}

fn read_zip_entry(path: &Path, name: &str) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("打开文件失败：{e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("不是有效的 Office 文件：{e}"))?;
    let mut entry = archive
        .by_name(name)
        .map_err(|e| format!("文件里找不到 {name}：{e}"))?;
    let mut out = String::new();
    entry
        .read_to_string(&mut out)
        .map_err(|e| format!("读取 {name} 失败：{e}"))?;
    Ok(out)
}

fn xml_text(xml: &str, text_tag: &[u8], break_tag: &[u8]) -> String {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = String::new();
    let mut in_text = false;
    let mut depth = 0usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.name();
                if name.as_ref() == text_tag {
                    in_text = true;
                }
                if name.as_ref() == break_tag {
                    depth += 1;
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                if name.as_ref() == text_tag {
                    in_text = false;
                }
                if name.as_ref() == break_tag {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        out.push('\n');
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                if e.name().as_ref() == b"w:tab" || e.name().as_ref() == b"w:br" {
                    out.push('\t');
                }
            }
            Ok(Event::Text(e)) => {
                if in_text {
                    if let Ok(text) = e.unescape() {
                        out.push_str(&text);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    out
}

fn extract_docx(path: &Path) -> Result<String, String> {
    let xml = read_zip_entry(path, "word/document.xml")?;
    let text = xml_text(&xml, b"w:t", b"w:p");
    if text.trim().is_empty() {
        Err("Word 文件里没有可提取的文字".into())
    } else {
        Ok(text)
    }
}

fn extract_pptx(path: &Path) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("打开文件失败：{e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("不是有效的 PPTX：{e}"))?;
    let mut slides: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let name = archive
            .by_index(i)
            .map(|f| f.name().to_string())
            .unwrap_or_default();
        if name.starts_with("ppt/slides/slide") && name.ends_with(".xml") {
            slides.push(name);
        }
    }
    slides.sort_by(|a, b| {
        let na = slide_number(a);
        let nb = slide_number(b);
        na.cmp(&nb)
    });
    let mut out = String::new();
    for (idx, name) in slides.iter().enumerate() {
        let xml = read_zip_entry(path, name)?;
        out.push_str(&format!("[第 {} 页]\n", idx + 1));
        out.push_str(&xml_text(&xml, b"a:t", b"a:p"));
        out.push('\n');
    }
    if out.trim().is_empty() {
        Err("PPTX 里没有可提取的文字".into())
    } else {
        Ok(out)
    }
}

fn slide_number(name: &str) -> u32 {
    name.rsplit('/')
        .next()
        .and_then(|n| n.strip_prefix("slide"))
        .and_then(|n| n.strip_suffix(".xml"))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Shared strings plus the first worksheet, as text and as a grid.
pub fn extract_xlsx(path: &Path) -> Result<(String, Vec<Vec<String>>), String> {
    let shared = read_zip_entry(path, "xl/sharedStrings.xml")
        .map(|xml| shared_strings(&xml))
        .unwrap_or_default();

    let mut sheet_name: Option<String> = None;
    {
        let file = std::fs::File::open(path).map_err(|e| format!("打开文件失败：{e}"))?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|e| format!("不是有效的 XLSX：{e}"))?;
        for i in 0..archive.len() {
            let name = archive
                .by_index(i)
                .map(|f| f.name().to_string())
                .unwrap_or_default();
            if name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml") {
                sheet_name = Some(name);
                break;
            }
        }
    }
    let Some(sheet_name) = sheet_name else {
        return Err("XLSX 里找不到工作表".into());
    };
    let xml = read_zip_entry(path, &sheet_name)?;
    let grid = parse_sheet(&xml, &shared);
    let mut text = String::new();
    for row in &grid {
        let line = row.join("\t");
        if !line.trim().is_empty() {
            text.push_str(&line);
            text.push('\n');
        }
    }
    if text.trim().is_empty() {
        Err("XLSX 里没有可提取的内容".into())
    } else {
        Ok((text, grid))
    }
}

fn shared_strings(xml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_t = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if e.name().as_ref() == b"t" {
                    in_t = true;
                }
            }
            Ok(Event::End(e)) => {
                if e.name().as_ref() == b"t" {
                    in_t = false;
                } else if e.name().as_ref() == b"si" {
                    out.push(std::mem::take(&mut current));
                }
            }
            Ok(Event::Text(e)) => {
                if in_t {
                    if let Ok(text) = e.unescape() {
                        current.push_str(&text);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    out
}

fn parse_sheet(xml: &str, shared: &[String]) -> Vec<Vec<String>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell_type = String::new();
    let mut cell_value = String::new();
    let mut inline_text = String::new();
    let mut in_value = false;
    let mut in_inline = false;
    let mut in_t = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                b"row" => {
                    row.clear();
                }
                b"c" => {
                    cell_type.clear();
                    cell_value.clear();
                    inline_text.clear();
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"t" {
                            cell_type = String::from_utf8_lossy(&attr.value).to_string();
                        }
                    }
                }
                b"v" => in_value = true,
                b"is" => in_inline = true,
                b"t" if in_inline => in_t = true,
                _ => {}
            },
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"v" => in_value = false,
                b"t" => in_t = false,
                b"is" => in_inline = false,
                b"c" => {
                    let value = if cell_type == "s" {
                        cell_value
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared.get(i).cloned())
                            .unwrap_or_default()
                    } else if cell_type == "inlineStr" {
                        inline_text.clone()
                    } else {
                        cell_value.trim().to_string()
                    };
                    row.push(value);
                }
                b"row" => {
                    rows.push(std::mem::take(&mut row));
                    if rows.len() >= 200 {
                        return rows;
                    }
                }
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if in_value {
                    if let Ok(text) = e.unescape() {
                        cell_value.push_str(&text);
                    }
                } else if in_t {
                    if let Ok(text) = e.unescape() {
                        inline_text.push_str(&text);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    rows
}
