//! The parts a text file is made of.
//!
//! A text file is not one thing.  A markdown document is made of
//! sections; a program is made of lines; a log is made of lines.  Both
//! can be read a piece at a time, and both can be changed a piece at a
//! time.  This module is where the pieces are found.
//!
//! The rule everything else rests on: **a piece is a range of the
//! file, and the pieces never overlap**.  A section is a heading and
//! what follows it, up to the *next* heading -- not up to the next
//! heading of the same level.  If a section swallowed its subsections,
//! then writing to it would write over them, and the caller would have
//! no way of saying "only this part".  So a section stops where the
//! next heading starts, and a caller who wants a whole tree asks for
//! the pieces one by one.
//!
//! Offsets are counted in characters, not bytes, because that is what
//! the reading interface already counts in.  A Chinese character is one
//! character here, the same as it is in the reply of
//! `GET /api/fs/content`.

use crate::content;
use crate::error::{AppError, AppResult};
use crate::models::AuthUser;
use crate::permissions::{check_access, AccessMode};
use crate::state::AppState;
use crate::util::{resolve_under_root, sha256_hex, virtual_path};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// How a file is cut into pieces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Markdown: a piece is a heading and the text under it.
    Markdown,
    /// Any other text: a piece is a line.
    Lines,
}

/// The name of a format, as the answer says it.
pub fn format_name(format: Format) -> &'static str {
    match format {
        Format::Markdown => "markdown",
        Format::Lines => "lines",
    }
}

/// The pieces of a file are cut one way or the other.
///
/// A file of a kind that has no pieces -- a picture, a pdf -- is
/// refused.  It can still be fetched and put back whole; it just
/// cannot be read a piece at a time, because it has no pieces.
pub fn format_of(path: &Path) -> AppResult<Format> {
    let ext = crate::util::extension(path);
    match ext.as_str() {
        ".md" | ".markdown" | ".mdown" | ".mkd" | ".mdx" => Ok(Format::Markdown),
        _ if crate::util::is_text_extension(&ext) => Ok(Format::Lines),
        _ => Err(AppError::Unsupported(format!(
            "这个格式还不能一段一段地改（{ext}）。整份取整份存是可以的。"
        ))),
    }
}

/// One piece of a file.
#[derive(Debug, Clone)]
pub struct Unit {
    /// Where it is in the list.  The list is in the order of the file.
    pub id: usize,
    /// How deep it sits.  Markdown only; a line has no depth.
    pub level: usize,
    /// The title of the heading.  Markdown only.
    pub heading: String,
    /// Where it sits among the headings, for a person to read.
    ///
    /// It is not an address: two headings can say the same thing, and a
    /// heading can be renamed.  The `id` is what a write is addressed
    /// by; this is only here so that a list of pieces reads like a
    /// table of contents.
    pub address: String,
    /// The first character of the piece.
    pub start: usize,
    /// Just past the last character of the piece.
    pub end: usize,
    /// The first character of the text that a write may replace.
    pub body_start: usize,
    /// Just past the last character of the text that a write may replace.
    pub body_end: usize,
    /// Where the piece gives way to the next one.
    ///
    /// The gap between the end of the text and this point -- the blank
    /// lines between two sections, the newline at the end of a line --
    /// belongs to neither, and a write leaves it alone.
    pub after: usize,
    /// The hash of the piece, for a write that says "only if it is
    /// still this".
    pub hash: String,
}

/// One line of a file, and where it is.
struct Line {
    /// The first character of the line.
    start: usize,
    /// Just past the last character of the line, before the newline.
    end: usize,
    /// Just past the newline that ends the line.
    next: usize,
    /// The text of the line, without the newline.
    text: String,
}

/// Cut the text into lines, and remember where each one is.
fn split_lines(text: &str) -> Vec<Line> {
    let total = text.chars().count();
    let mut lines: Vec<Line> = Vec::new();
    let mut offset = 0usize;
    for raw in text.split('\n') {
        let len = raw.chars().count();
        let start = offset;
        let end = offset + len;
        offset = end + 1;
        lines.push(Line {
            start,
            end,
            next: offset.min(total),
            text: raw.to_string(),
        });
    }
    // A file that ends with a newline leaves an empty piece behind that
    // is not really there.  It would show up as a line of its own and
    // could be written to, which would be a way of writing "nothing" and
    // being told that something was written.
    if lines.len() > 1 {
        if let Some(last) = lines.last() {
            if last.text.is_empty() && last.start >= total {
                lines.pop();
            }
        }
    }
    lines
}

/// A heading found in the text.
struct Heading {
    /// How deep it is: 1 for `#`, 6 for `######`.
    level: usize,
    /// The title, without the `#`s.
    title: String,
    /// The first line of the heading.
    first: usize,
    /// The last line of the heading.  A setext heading takes two lines.
    last: usize,
}

/// Find the headings of a markdown document.
///
/// A heading is an ATX line (`#` to `######`) or a line of text with
/// a line of `=` or `-` under it.  The `#` inside a code fence is a
/// `#` and nothing else.
fn scan_headings(lines: &[Line]) -> Vec<Heading> {
    let mut headings: Vec<Heading> = Vec::new();
    // The fence we are inside, if any: the character it is made of and
    // how many of them there are.
    let mut fence: Option<(char, usize)> = None;
    let mut i = 0usize;
    while i < lines.len() {
        let line = &lines[i];
        if let Some((marker, len)) = fence {
            if closes_fence(&line.text, marker, len) {
                fence = None;
            }
            i += 1;
            continue;
        }
        if let Some((marker, len)) = opens_fence(&line.text) {
            fence = Some((marker, len));
            i += 1;
            continue;
        }
        if let Some((level, title)) = atx_heading(&line.text) {
            headings.push(Heading {
                level,
                title,
                first: i,
                last: i,
            });
            i += 1;
            continue;
        }
        // A setext heading: the line above is the title, this line is
        // the underline.  The line above has to be text -- a heading
        // has its own `#`s, and a fence has its own markers.
        if let Some(level) = setext_level(&line.text) {
            if let Some(prev) = i.checked_sub(1) {
                let above = &lines[prev];
                let usable = !above.text.trim().is_empty()
                    && atx_heading(&above.text).is_none()
                    && opens_fence(&above.text).is_none();
                if usable {
                    headings.push(Heading {
                        level,
                        title: above.text.trim().to_string(),
                        first: prev,
                        last: i,
                    });
                    i += 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    headings
}

/// An ATX heading: `#` to `######`, indented by at most three spaces.
fn atx_heading(text: &str) -> Option<(usize, String)> {
    let indent = text.chars().take_while(|c| c.is_whitespace()).count();
    if indent > 3 {
        return None;
    }
    let trimmed = text.trim_start();
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &trimmed[hashes..];
    if rest.is_empty() {
        return Some((hashes, String::new()));
    }
    // `#hashtag` is a hashtag, not a heading.  CommonMark wants a
    // space after the `#`s, and so does this.
    let first = rest.chars().next().unwrap();
    if first != ' ' && first != '\t' {
        return None;
    }
    Some((hashes, strip_closing_hashes(rest)))
}

/// Take the closing `#`s off a heading, when they are closing.
fn strip_closing_hashes(rest: &str) -> String {
    let content = rest.trim();
    if !content.ends_with('#') {
        return content.to_string();
    }
    let without = content.trim_end_matches('#');
    // A closing run has to be set apart from the text by a space.  The
    // `C#` at the end of a heading is part of the heading.
    if without.len() < content.len() && without.ends_with(' ') {
        without.trim_end().to_string()
    } else {
        content.to_string()
    }
}

/// A line of `=` or `-` under a line of text: a setext heading.
fn setext_level(text: &str) -> Option<usize> {
    let indent = text.chars().take_while(|c| c.is_whitespace()).count();
    if indent > 3 {
        return None;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().all(|c| c == '=') {
        return Some(1);
    }
    if trimmed.chars().all(|c| c == '-') {
        return Some(2);
    }
    None
}

/// The fence a line opens, if it opens one.
fn opens_fence(text: &str) -> Option<(char, usize)> {
    let indent = text.chars().take_while(|c| c.is_whitespace()).count();
    if indent > 3 {
        return None;
    }
    let trimmed = text.trim_start();
    for marker in ['`', '~'] {
        let count = trimmed.chars().take_while(|c| *c == marker).count();
        if count >= 3 {
            // The inside of a backtick fence may not hold a backtick.
            if marker == '`' && trimmed[count..].contains('`') {
                return None;
            }
            return Some((marker, count));
        }
    }
    None
}

/// Whether a line closes a fence that is open.
fn closes_fence(text: &str, marker: char, len: usize) -> bool {
    let trimmed = text.trim();
    let count = trimmed.chars().take_while(|c| *c == marker).count();
    count >= len && trimmed.chars().all(|c| c == marker || c.is_whitespace())
}

/// The pieces of a text, in the order of the text.
pub fn list_units(text: &str, format: Format) -> Vec<Unit> {
    match format {
        Format::Markdown => markdown_units(text),
        Format::Lines => line_units(text),
    }
}

/// The pieces of a markdown document: one per heading.
fn markdown_units(text: &str) -> Vec<Unit> {
    let total = text.chars().count();
    let lines = split_lines(text);
    let headings = scan_headings(&lines);
    let mut units = Vec::new();
    // The headings that are still open above the current one, so that
    // a piece can say where it sits in the tree.
    let mut stack: Vec<(usize, String)> = Vec::new();
    for (index, heading) in headings.iter().enumerate() {
        while let Some(top) = stack.last() {
            if top.0 >= heading.level {
                stack.pop();
            } else {
                break;
            }
        }
        stack.push((heading.level, heading.title.clone()));
        let address = stack
            .iter()
            .map(|(_, title)| title.clone())
            .collect::<Vec<_>>()
            .join(" › ");

        let start = lines[heading.first].start;
        // The heading block ends where the text under it begins.
        let block_end = lines[heading.last].next;
        // The piece gives way where the next heading begins.
        let after = match headings.get(index + 1) {
            Some(next) => lines[next.first].start,
            None => total,
        };
        let (body_start, body_end) = body_range(&lines, heading, after, block_end);
        let piece = slice(text, start, body_end);
        units.push(Unit {
            id: index + 1,
            level: heading.level,
            heading: heading.title.clone(),
            address,
            start,
            end: body_end,
            body_start,
            body_end,
            after,
            hash: sha256_hex(piece.as_bytes()),
        });
    }
    units
}

/// Where the text that may be written lies.
///
/// The text under a heading runs from the first line that has something
/// on it to the last one that does.  The blank lines in front of it and
/// behind it belong to neither: they are the gap between two pieces,
/// and a gap is left alone when a piece is written.
fn body_range(
    lines: &[Line],
    heading: &Heading,
    after: usize,
    block_end: usize,
) -> (usize, usize) {
    let mut body_start = block_end;
    let mut body_end = block_end;
    let mut i = heading.last + 1;
    while i < lines.len() && lines[i].start < after {
        let line = &lines[i];
        if !line.text.trim().is_empty() {
            if body_end == block_end {
                // The first line that has something on it.
                body_start = line.start;
            }
            body_end = line.end;
        }
        i += 1;
    }
    (body_start, body_end)
}

/// The pieces of any other text: one per line.
fn line_units(text: &str) -> Vec<Unit> {
    let total = text.chars().count();
    let lines = split_lines(text);
    let mut units = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let piece = slice(text, line.start, line.end);
        let after = match lines.get(index + 1) {
            Some(next) => next.start,
            None => total,
        };
        units.push(Unit {
            id: index + 1,
            level: 0,
            heading: String::new(),
            address: String::new(),
            start: line.start,
            end: line.end,
            body_start: line.start,
            body_end: line.end,
            after,
            hash: sha256_hex(piece.as_bytes()),
        });
    }
    units
}

/// Take a range of characters out of the text.
fn slice(text: &str, start: usize, end: usize) -> String {
    text.chars().skip(start).take(end.saturating_sub(start)).collect()
}

/// Put a piece of text in place of a range of the text.
fn splice(text: &str, start: usize, end: usize, new_text: &str) -> String {
    let mut whole = String::with_capacity(text.len() + new_text.len());
    whole.push_str(&text.chars().take(start).collect::<String>());
    whole.push_str(new_text);
    whole.push_str(&text.chars().skip(end).collect::<String>());
    whole
}

/// The whole piece, as it is in the file.
pub fn piece_text(text: &str, unit: &Unit) -> String {
    slice(text, unit.start, unit.end)
}

/// The part of the piece that a write may replace.
pub fn body_text(text: &str, unit: &Unit) -> String {
    slice(text, unit.body_start, unit.body_end)
}

/// How one piece is described.
fn unit_json(unit: &Unit) -> Value {
    json!({
        "id": unit.id,
        "level": unit.level,
        "heading": unit.heading,
        "address": unit.address,
        "start": unit.start,
        "end": unit.end,
        "body_start": unit.body_start,
        "body_end": unit.body_end,
        "chars": unit.end - unit.start,
        "hash": unit.hash,
    })
}

/// The file, its text, and the way it is cut into pieces.
fn open(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
) -> AppResult<(PathBuf, Format, String, String)> {
    let target = resolve_under_root(&state.cfg.storage_root, requested)?;
    check_access(state, user, &target, AccessMode::Read)?;
    if !target.is_file() {
        return Err(AppError::NotFound("找不到这个文件".into()));
    }
    let format = format_of(&target)?;
    let text = content::read_text(&target)?;
    let hash = sha256_hex(text.as_bytes());
    Ok((target, format, text, hash))
}

/// The piece with this number.
fn find_unit(text: &str, format: Format, id: usize) -> AppResult<Unit> {
    list_units(text, format)
        .into_iter()
        .find(|u| u.id == id)
        .ok_or_else(|| AppError::NotFound(format!("这个文件里没有第 {id} 块")))
}

/// Make sure the piece is still the one the caller read.
///
/// The condition is on the piece, not on the file: a piece can still
/// be written after another part of the file has moved on, as long as
/// the piece itself is what the caller read.
fn check_unit(unit: &Unit, if_match: Option<&str>) -> AppResult<()> {
    let Some(want) = if_match.map(str::trim).map(|s| s.trim_matches('"')) else {
        return Ok(());
    };
    if want.is_empty() || want == "*" {
        return Ok(());
    }
    if want != unit.hash {
        return Err(AppError::Conflict(format!(
            "这一块在你读之后被人改过了。你手上的是 {want}，现在是 {}。重新读一次再写。",
            unit.hash
        )));
    }
    Ok(())
}

/// The text that goes where the body was.
///
/// A piece whose text is followed at once by the next heading has no
/// line break between the two, so a body written there has to bring
/// its own.  Otherwise the two would run together.
fn with_separator(text: &str, unit: &Unit, new_body: String) -> String {
    let total = text.chars().count();
    if unit.body_end != unit.after {
        // There is a gap, and the gap stays.
        return new_body;
    }
    if unit.after >= total {
        // Nothing follows, so there is nothing to be separate from.
        return new_body;
    }
    if new_body.is_empty() || new_body.ends_with('\n') {
        return new_body;
    }
    format!("{new_body}\n")
}

/// The pieces of a file.
pub fn list(state: &AppState, user: &AuthUser, requested: &str) -> AppResult<Value> {
    let (target, format, text, hash) = open(state, user, requested)?;
    let units = list_units(&text, format);
    Ok(json!({
        "path": virtual_path(&state.cfg.storage_root, &target),
        "format": format_name(format),
        "hash": hash,
        "total_chars": text.chars().count(),
        "units": units.iter().map(unit_json).collect::<Vec<_>>(),
    }))
}

/// One piece of a file.
pub fn read(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    id: usize,
    if_match: Option<&str>,
) -> AppResult<Value> {
    let (target, format, text, hash) = open(state, user, requested)?;
    let unit = find_unit(&text, format, id)?;
    check_unit(&unit, if_match)?;
    Ok(json!({
        "path": virtual_path(&state.cfg.storage_root, &target),
        "format": format_name(format),
        "hash": hash,
        "unit": unit_json(&unit),
        "text": piece_text(&text, &unit),
        "body": body_text(&text, &unit),
    }))
}

/// Replace the text under a piece.
pub async fn replace(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    id: usize,
    new_body: String,
    if_match: Option<&str>,
) -> AppResult<Value> {
    let target = content::target_for_write(state, user, requested)?;
    let loaded = content::load(&target)?;
    let format = format_of(&target)?;
    let unit = find_unit(&loaded.text, format, id)?;
    check_unit(&unit, if_match)?;
    let body = with_separator(&loaded.text, &unit, new_body);
    let whole = splice(&loaded.text, unit.body_start, unit.body_end, &body);
    let written = content::save(
        state,
        user,
        &target,
        &whole,
        &format!("被接口改了第 {id} 块"),
    )
    .await?;
    let units = list_units(&whole, format);
    let after = units.iter().find(|u| u.start == unit.start);
    Ok(content::reply(
        state,
        &target,
        &written,
        json!({"unit": after.map(unit_json)}),
    ))
}

/// Put text at the end of the text under a piece.
pub async fn append(
    state: &AppState,
    user: &AuthUser,
    requested: &str,
    id: usize,
    text: String,
    if_match: Option<&str>,
) -> AppResult<Value> {
    let target = content::target_for_write(state, user, requested)?;
    let loaded = content::load(&target)?;
    let format = format_of(&target)?;
    let unit = find_unit(&loaded.text, format, id)?;
    check_unit(&unit, if_match)?;
    let mut body = body_text(&loaded.text, &unit);
    // The new text goes on a line of its own.
    if !body.is_empty() && !body.ends_with('\n') && !text.starts_with('\n') {
        body.push('\n');
    }
    body.push_str(&text);
    let body = with_separator(&loaded.text, &unit, body);
    let whole = splice(&loaded.text, unit.body_start, unit.body_end, &body);
    let written = content::save(
        state,
        user,
        &target,
        &whole,
        &format!("被接口在第 {id} 块后面追加了一段"),
    )
    .await?;
    let units = list_units(&whole, format);
    let after = units.iter().find(|u| u.start == unit.start);
    Ok(content::reply(
        state,
        &target,
        &written,
        json!({"unit": after.map(unit_json)}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::sync::Arc;

    /// A state of its own in a fresh directory.
    fn state_at(root: PathBuf) -> Arc<AppState> {
        let cfg = Config {
            storage_root: root.clone(),
            data_dir: root.join(".simplefilemanager"),
            backup_root: None,
            bind: String::new(),
            init_password: String::new(),
            allow_insecure_no_auth: true,
            llm_base_url: String::new(),
            llm_model: String::new(),
            llm_api_key: String::new(),
            embedding_base_url: String::new(),
            embedding_model: String::new(),
            embedding_api_key: String::new(),
            ocr_base_url: String::new(),
            ocr_api_key: String::new(),
            image_embedding_base_url: String::new(),
            max_chunk_bytes: 0,
        };
        std::fs::create_dir_all(&cfg.data_dir).unwrap();
        AppState::new(cfg).unwrap()
    }

    fn admin() -> AuthUser {
        AuthUser {
            id: "u1".into(),
            username: "admin".into(),
            role: "admin".into(),
            scopes: None,
            token_id: None,
            default_mode: None,
            max_mode: None,
            sandbox: None,
        }
    }

    /// The headings of a markdown document.
    fn headings(text: &str) -> Vec<(usize, String)> {
        list_units(text, Format::Markdown)
            .into_iter()
            .map(|u| (u.level, u.heading))
            .collect()
    }

    #[test]
    fn a_hash_inside_a_code_fence_is_not_a_heading() {
        let text = "# 真的标题\n\n```python\n# 这是注释\n```\n\n## 另一个\n";
        assert_eq!(
            headings(text),
            vec![(1, "真的标题".to_string()), (2, "另一个".to_string())]
        );
    }

    #[test]
    fn a_section_stops_at_the_next_heading() {
        let text = "# 一\n\n内容一\n\n## 二\n\n内容二\n";
        let units = list_units(text, Format::Markdown);
        assert_eq!(units.len(), 2);
        // The text of the second section is not part of the first one.
        assert_eq!(body_text(text, &units[0]), "内容一");
        assert_eq!(body_text(text, &units[1]), "内容二");
    }

    #[test]
    fn the_sections_do_not_overlap() {
        let text = "# 一\n\n内容一\n\n## 二\n\n内容二\n\n### 三\n\n内容三\n";
        let units = list_units(text, Format::Markdown);
        assert_eq!(units.len(), 3);
        for pair in units.windows(2) {
            assert!(pair[0].end <= pair[1].start, "two sections overlap");
        }
    }

    #[test]
    fn a_setext_heading_is_a_heading() {
        let text = "标题\n=====\n\n正文\n";
        assert_eq!(headings(text), vec![(1, "标题".to_string())]);
        let units = list_units(text, Format::Markdown);
        assert_eq!(body_text(text, &units[0]), "正文");
    }

    #[test]
    fn a_hash_without_a_space_is_not_a_heading() {
        assert!(headings("#hashtag\n").is_empty());
    }

    #[test]
    fn seven_hashes_are_not_a_heading() {
        assert!(headings("####### 太多了\n").is_empty());
    }

    #[test]
    fn the_lines_of_a_text_are_pieces() {
        let text = "一\n二\n三";
        let units = list_units(text, Format::Lines);
        assert_eq!(units.len(), 3);
        assert_eq!(body_text(text, &units[0]), "一");
        assert_eq!(body_text(text, &units[2]), "三");
        // The gap between two lines is the newline, and it is left
        // alone when a line is written.
        assert_eq!(units[0].after, 2);
    }

    #[tokio::test]
    async fn a_section_can_be_written_without_touching_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.md"), "# 一\n\n内容一\n\n## 二\n\n内容二\n").unwrap();
        let state = state_at(root.clone());

        replace(&state, &admin(), "/a.md", 1, "改过的内容".to_string(), None)
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("a.md")).unwrap(),
            "# 一\n\n改过的内容\n\n## 二\n\n内容二\n"
        );
    }

    #[tokio::test]
    async fn a_section_with_nothing_in_it_still_gets_a_line_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.md"), "# 一\n## 二\n").unwrap();
        let state = state_at(root.clone());

        replace(&state, &admin(), "/a.md", 1, "内容".to_string(), None)
            .await
            .unwrap();
        // Without the line break the section and the heading after it
        // would have run together.
        assert_eq!(
            std::fs::read_to_string(root.join("a.md")).unwrap(),
            "# 一\n内容\n## 二\n"
        );
    }

    #[tokio::test]
    async fn text_can_be_added_to_the_end_of_a_section() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.md"), "# 一\n\n内容一\n").unwrap();
        let state = state_at(root.clone());

        append(&state, &admin(), "/a.md", 1, "新的一段".to_string(), None)
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("a.md")).unwrap(),
            "# 一\n\n内容一\n新的一段\n"
        );
    }
}
