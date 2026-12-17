use comrak::nodes::{Node, NodeValue};
use comrak::{Arena, Options, parse_document};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

const APPROXIMATE_THRESHOLD: f64 = 0.6;
const APPROXIMATE_LIMIT: usize = 600_000;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReaderHeading {
    pub(crate) start: usize,
    pub(crate) text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReaderBlock {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReaderDocument {
    pub(crate) text: String,
    pub(crate) len: usize,
    pub(crate) headings: Vec<ReaderHeading>,
    pub(crate) blocks: Vec<ReaderBlock>,
}

fn collapse_marker_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"^:::(?:collapse(?: closed)?)?\s*$").unwrap())
}

fn alert_marker_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)^(>[ \t]*)\[!(?:note|tip|important|warning|caution)\][ \t]*$").unwrap()
    })
}

fn insert_marker_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"\+\+([^+]+)\+\+").unwrap())
}

/** Drops the markers of Pond's own Markdown, so only their words remain. */
fn without_pond_markers(markdown: &str) -> String {
    markdown
        .split('\n')
        .map(|line| {
            if collapse_marker_regex().is_match(line) {
                String::new()
            } else {
                let line = alert_marker_regex().replace(line, "$1");
                insert_marker_regex().replace_all(&line, "$1").into_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Default)]
struct ReaderBuilder {
    text: String,
    len: usize,
    headings: Vec<ReaderHeading>,
    blocks: Vec<ReaderBlock>,
}

impl ReaderBuilder {
    fn append(&mut self, text: &str) {
        self.len += text.chars().map(char::len_utf16).sum::<usize>();
        self.text.push_str(text);
    }

    fn block(&mut self) {
        if self.len > 0 && !self.text.ends_with('\n') {
            self.append("\n");
        }
    }

    fn trimmed_end_len(&self) -> usize {
        self.len
            - self
                .text
                .chars()
                .rev()
                .take_while(|char| *char == '\n')
                .count()
    }

    fn ends_with_whitespace(&self) -> bool {
        self.text.chars().next_back().is_some_and(is_js_whitespace)
    }

    fn leaf(&mut self, start: usize, start_line: usize, end_line: usize, is_leaf: bool) {
        if !is_leaf {
            return;
        }
        let end = self.trimmed_end_len();
        if end <= start {
            return;
        }
        self.blocks.push(ReaderBlock {
            start,
            end,
            start_line,
            end_line,
        });
    }
}

fn is_leaf_block(value: &NodeValue) -> bool {
    matches!(
        value,
        NodeValue::Paragraph
            | NodeValue::Heading(_)
            | NodeValue::CodeBlock(_)
            | NodeValue::Table(_)
    )
}

fn is_spacing_block(value: &NodeValue) -> bool {
    matches!(
        value,
        NodeValue::Paragraph
            | NodeValue::Heading(_)
            | NodeValue::CodeBlock(_)
            | NodeValue::BlockQuote
            | NodeValue::List(_)
            | NodeValue::Item(_)
            | NodeValue::Table(_)
            | NodeValue::TableRow(_)
            | NodeValue::ThematicBreak(_)
            | NodeValue::HtmlBlock(_)
    )
}

fn node_lines(node: Node<'_>) -> (usize, usize) {
    let data = node.data.borrow();
    (data.sourcepos.start.line, data.sourcepos.end.line)
}

fn walk_markdown_node(node: Node<'_>, reader: &mut ReaderBuilder) {
    let value = &node.data.borrow().value;
    match value {
        NodeValue::Text(text) => {
            reader.append(text);
            return;
        }
        NodeValue::Code(code) => {
            reader.append(&code.literal);
            return;
        }
        NodeValue::SoftBreak | NodeValue::LineBreak => {
            reader.append("\n");
            return;
        }
        NodeValue::Image(_) | NodeValue::HtmlInline(_) | NodeValue::HtmlBlock(_) => return,
        NodeValue::TableCell => {
            if reader.len > 0 && !reader.ends_with_whitespace() {
                reader.append(" ");
            }
            for child in node.children() {
                walk_markdown_node(child, reader);
            }
            return;
        }
        NodeValue::Heading(_) => {
            reader.block();
            let start = reader.len;
            for child in node.children() {
                walk_markdown_node(child, reader);
            }
            let heading_text = slice_utf16_string(&reader.text, start, reader.len)
                .trim()
                .to_string();
            reader.headings.push(ReaderHeading {
                start,
                text: heading_text,
            });
            let (start_line, end_line) = node_lines(node);
            reader.leaf(start, start_line, end_line, true);
            reader.block();
            return;
        }
        NodeValue::CodeBlock(code) => {
            reader.block();
            let start = reader.len;
            reader.append(&code.literal);
            let (start_line, end_line) = node_lines(node);
            reader.leaf(start, start_line, end_line, true);
            reader.block();
            return;
        }
        NodeValue::ThematicBreak(_) | NodeValue::FootnoteDefinition(_) => return,
        _ => {}
    }

    if is_spacing_block(value) {
        reader.block();
    }
    let start = reader.len;
    for child in node.children() {
        walk_markdown_node(child, reader);
    }
    let (start_line, end_line) = node_lines(node);
    reader.leaf(start, start_line, end_line, is_leaf_block(value));
}

/** The words a reader sees in this Markdown, and where each heading starts.
 * Positions are JavaScript UTF-16 string offsets, because Excerpt files store those offsets. */
pub(crate) fn reader_document(markdown: &str) -> ReaderDocument {
    let markdown = without_pond_markers(markdown);
    let arena = Arena::new();
    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    let root = parse_document(&arena, &markdown, &options);
    let mut reader = ReaderBuilder::default();
    walk_markdown_node(root, &mut reader);

    let trailing_newlines = reader
        .text
        .chars()
        .rev()
        .take_while(|char| *char == '\n')
        .count();
    if trailing_newlines > 0 {
        let byte_len = reader.text.len();
        let trim_bytes = reader
            .text
            .chars()
            .rev()
            .take(trailing_newlines)
            .map(char::len_utf8)
            .sum::<usize>();
        reader.text.truncate(byte_len - trim_bytes);
        reader.len -= trailing_newlines;
    }
    ReaderDocument {
        text: reader.text,
        len: reader.len,
        headings: reader.headings,
        blocks: reader.blocks,
    }
}

pub(crate) fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

pub(crate) fn utf16_units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn utf16_byte_index(text: &str, offset: usize) -> usize {
    if offset == 0 {
        return 0;
    }
    let mut units = 0usize;
    for (byte, char) in text.char_indices() {
        if units >= offset {
            return byte;
        }
        units += char.len_utf16();
    }
    text.len()
}

pub(crate) fn slice_utf16_string(text: &str, start: usize, end: usize) -> String {
    let len = utf16_len(text);
    let start = start.min(len);
    let end = end.min(len).max(start);
    let byte_start = utf16_byte_index(text, start);
    let byte_end = utf16_byte_index(text, end);
    text[byte_start..byte_end].to_string()
}

fn is_js_whitespace(char: char) -> bool {
    char.is_whitespace() || char == '\u{feff}'
}

fn straighten(text: &str) -> String {
    text.chars()
        .map(|char| match char {
            '‘' | '’' | '‚' | '‛' | '′' => "'".to_string(),
            '“' | '”' | '„' | '‟' | '″' => "\"".to_string(),
            '–' | '—' | '−' => "-".to_string(),
            '…' => "...".to_string(),
            '\u{a0}' => " ".to_string(),
            _ => char.to_string(),
        })
        .collect()
}

pub(crate) fn is_js_whitespace_char(char: char) -> bool {
    is_js_whitespace(char)
}

#[derive(Debug, Clone)]
pub(crate) struct CanonicalText {
    pub(crate) units: Vec<u16>,
    map: Vec<usize>,
    ends: Vec<usize>,
}

/** Text as it's compared, with a UTF-16-position map back to the original. */
pub(crate) fn canonicalize(source: &str) -> CanonicalText {
    let mut units = Vec::new();
    let mut map = Vec::new();
    let mut ends = Vec::new();
    let mut index = 0usize;
    for char in source.chars() {
        let char_len = char.len_utf16();
        if !is_js_whitespace(char) {
            let normalized: String = char.to_string().nfkc().collect();
            let straightened = straighten(&normalized);
            let folded: String = straightened.chars().flat_map(char::to_lowercase).collect();
            for piece in folded.chars() {
                if is_js_whitespace(piece) {
                    continue;
                }
                let piece_units: Vec<u16> = piece.to_string().encode_utf16().collect();
                let piece_len = piece_units.len();
                units.extend(piece_units);
                for _ in 0..piece_len {
                    map.push(index);
                    ends.push(index + char_len);
                }
            }
        }
        index += char_len;
    }
    map.push(utf16_len(source));
    CanonicalText { units, map, ends }
}

fn canonical_units(source: &str) -> Vec<u16> {
    canonicalize(source).units
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct QuoteMatch {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) score: f64,
}

fn agree_backwards(a: &[u16], b: &[u16]) -> usize {
    let mut count = 0usize;
    while count < a.len() && count < b.len() && a[a.len() - 1 - count] == b[b.len() - 1 - count] {
        count += 1;
    }
    count
}

fn agree_forwards(a: &[u16], b: &[u16]) -> usize {
    let mut count = 0usize;
    while count < a.len() && count < b.len() && a[count] == b[count] {
        count += 1;
    }
    count
}

fn back_to(canonical: &CanonicalText, start: usize, end: usize) -> (usize, usize) {
    let from = canonical.map.get(start).copied().unwrap_or(0);
    let to = end
        .checked_sub(1)
        .and_then(|last| canonical.ends.get(last))
        .copied()
        .or_else(|| canonical.map.get(end).copied())
        .unwrap_or(from);
    (from, from.max(to))
}

fn find_units(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from.min(haystack.len()));
    }
    if from >= haystack.len() || needle.len() > haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|index| from + index)
}

fn quote_parts(quote: &Value) -> Option<(Vec<u16>, Vec<u16>, Vec<u16>)> {
    Some((
        canonical_units(quote.get("exact")?.as_str()?),
        canonical_units(quote.get("prefix").and_then(Value::as_str).unwrap_or("")),
        canonical_units(quote.get("suffix").and_then(Value::as_str).unwrap_or("")),
    ))
}

/** Finds the quote exactly; context outweighs distance just like upstream. */
pub(crate) fn find_exact_quote(
    canonical: &CanonicalText,
    quote: &Value,
    hint: Option<f64>,
) -> Option<QuoteMatch> {
    let (exact, prefix, suffix) = quote_parts(quote)?;
    if exact.is_empty() {
        return None;
    }
    let haystack = &canonical.units;
    let mut best: Option<(usize, f64)> = None;
    let mut from = 0usize;
    while let Some(at) = find_units(haystack, &exact, from) {
        let before_start = at.saturating_sub(prefix.len());
        let before = &haystack[before_start..at];
        let after_end = (at + exact.len() + suffix.len()).min(haystack.len());
        let after = &haystack[(at + exact.len()).min(haystack.len())..after_end];
        let context = agree_backwards(before, &prefix) + agree_forwards(after, &suffix);
        let distance = match hint {
            Some(hint) if !haystack.is_empty() => (at as f64 / haystack.len() as f64 - hint).abs(),
            _ => 0.0,
        };
        let score = context as f64 - distance;
        if best.is_none_or(|(_, best_score)| score > best_score) {
            best = Some((at, score));
        }
        from = at + 1;
    }
    let (at, _) = best?;
    let (start, end) = back_to(canonical, at, at + exact.len());
    Some(QuoteMatch {
        start,
        end,
        score: 1.0,
    })
}

fn trigrams(text: &[u16]) -> HashMap<[u16; 3], usize> {
    let mut counts = HashMap::new();
    if text.len() < 3 {
        return counts;
    }
    for index in 0..=(text.len() - 3) {
        let gram = [text[index], text[index + 1], text[index + 2]];
        *counts.entry(gram).or_insert(0) += 1;
    }
    counts
}

fn dice(a: &HashMap<[u16; 3], usize>, b: &HashMap<[u16; 3], usize>) -> f64 {
    let mut shared = 0usize;
    let mut total = a.values().sum::<usize>();
    for (gram, count) in b {
        total += count;
        shared += (*count).min(a.get(gram).copied().unwrap_or(0));
    }
    if total == 0 {
        0.0
    } else {
        (2.0 * shared as f64) / total as f64
    }
}

/** Finds a reworded passage by shared three-letter UTF-16 runs. */
pub(crate) fn find_similar_quote(
    canonical: &CanonicalText,
    quote: &Value,
    hint: Option<f64>,
) -> Option<QuoteMatch> {
    let (exact, _, _) = quote_parts(quote)?;
    let haystack = &canonical.units;
    if exact.len() < 12 || haystack.len() > APPROXIMATE_LIMIT {
        return None;
    }
    let wanted = trigrams(&exact);
    let length = exact.len();
    let stride = (length / 10).max(1);
    let near = |at: usize| match hint {
        Some(hint) if !haystack.is_empty() => {
            (at as f64 / haystack.len() as f64 - hint).abs() * 0.05
        }
        _ => 0.0,
    };
    let mut best = (0usize, length, -1.0f64);
    let last_start = haystack
        .len()
        .saturating_sub((length as f64 * 0.75).floor() as usize);
    let mut at = 0usize;
    while at <= last_start {
        let end = (at + length).min(haystack.len());
        let score = dice(&trigrams(&haystack[at..end]), &wanted) - near(at);
        if score > best.2 {
            best = (at, length, score);
        }
        at += stride;
    }
    if best.2 < 0.0 {
        return None;
    }
    let step = (stride / 4).max(1);
    let coarse = best;
    let mut refine_at = coarse.0.saturating_sub(stride);
    while refine_at <= coarse.0 + stride {
        let mut scale = 0.75f64;
        while scale <= 1.251 {
            let size = ((length as f64) * scale).round().max(3.0) as usize;
            if refine_at + size <= haystack.len() + 1 {
                let end = (refine_at + size).min(haystack.len());
                let score = dice(&trigrams(&haystack[refine_at..end]), &wanted) - near(refine_at);
                if score > best.2 {
                    best = (refine_at, size, score);
                }
            }
            scale += 0.05;
        }
        refine_at += step;
    }
    let similarity = best.2 + near(best.0);
    if similarity < APPROXIMATE_THRESHOLD {
        return None;
    }
    let end = haystack.len().min(best.0 + best.1);
    let (start, end) = back_to(canonical, best.0, end);
    Some(QuoteMatch {
        start,
        end,
        score: similarity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonicalization_removes_space_and_maps_utf16_positions() {
        let canonical = canonicalize("A “é” 😊 x");
        assert_eq!(String::from_utf16_lossy(&canonical.units), "a\"é\"😊x");
        assert_eq!(canonical.map.len(), canonical.units.len() + 1);
        let quote = json!({"exact":"a e x","prefix":"","suffix":""});
        assert_eq!(find_exact_quote(&canonical, &quote, None), None);
        let quote = json!({"exact":"a\"é\"😊x","prefix":"","suffix":""});
        let found = find_exact_quote(&canonical, &quote, None).unwrap();
        assert_eq!((found.start, found.end), (0, 10));
    }

    #[test]
    fn canonicalization_matches_upstream_unicode_folding_and_mapping() {
        let cases = [
            (
                "A “é” 😊 x",
                "a\"é\"😊x",
                vec![0, 2, 3, 4, 6, 6, 9, 10],
                vec![1, 3, 4, 5, 8, 8, 10],
            ),
            (
                "ﬃ ﬀ ①²³",
                "ffiff123",
                vec![0, 0, 0, 2, 2, 4, 5, 6, 7],
                vec![1, 1, 1, 3, 3, 5, 6, 7],
            ),
            (
                "İẞß Ὀδυσσεύς",
                "i̇ßßὀδυσσεύς",
                vec![0, 0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12],
                vec![1, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12],
            ),
            (
                "a\u{a0}b…—c",
                "ab...-c",
                vec![0, 2, 3, 3, 3, 4, 5, 6],
                vec![1, 3, 4, 4, 4, 5, 6],
            ),
            (
                "e\u{301} É \u{feff}x",
                "e\u{301}éx",
                vec![0, 1, 3, 6, 7],
                vec![1, 2, 4, 7],
            ),
        ];
        for (source, text, map, ends) in cases {
            let canonical = canonicalize(source);
            assert_eq!(
                String::from_utf16_lossy(&canonical.units),
                text,
                "text for {source:?}"
            );
            assert_eq!(canonical.map, map, "map for {source:?}");
            assert_eq!(canonical.ends, ends, "ends for {source:?}");
        }
    }

    #[test]
    fn exact_quote_prefers_context_before_position() {
        let canonical = canonicalize("zero target one target two");
        let quote = json!({"exact":"target","prefix":"one","suffix":"two"});
        let found = find_exact_quote(&canonical, &quote, Some(0.0)).unwrap();
        assert_eq!(
            slice_utf16_string("zero target one target two", found.start, found.end),
            "target"
        );
        assert!(found.start > 10);
    }

    #[test]
    fn reader_document_tracks_headings_blocks_and_plain_text() {
        let document = reader_document(
            "# Title\n\nFirst **bold** paragraph.\n\n- one\n- two\n\n```rust\ncode();\n```\n",
        );
        assert_eq!(
            document.text,
            "Title\nFirst bold paragraph.\none\ntwo\ncode();"
        );
        assert_eq!(document.headings[0].text, "Title");
        let positions = document
            .blocks
            .iter()
            .map(|block| (block.start, block.end, block.start_line, block.end_line))
            .collect::<Vec<_>>();
        assert_eq!(
            positions,
            vec![
                (0, 5, 1, 1),
                (6, 27, 3, 3),
                (28, 31, 5, 5),
                (32, 35, 6, 6),
                (36, 43, 8, 10)
            ]
        );
    }

    #[test]
    fn reader_document_drops_images_html_and_pond_insert_markers() {
        let document = reader_document("Before ![alt](image.png) ++kept++ <span>gone</span> after");
        assert_eq!(document.text, "Before  kept gone after");
        assert_eq!(document.blocks[0].start, 0);
        assert_eq!(document.blocks[0].end, 23);
    }

    #[test]
    fn reader_document_matches_upstream_representative_markdown_shapes() {
        let cases = [
            (
                "| a | b |\n|---|---|\n| c | d |\n",
                "a b\nc d",
                vec![(0, 7, 1, 3)],
            ),
            (
                "> quote\n>\n> - item",
                "quote\nitem",
                vec![(0, 5, 1, 1), (6, 10, 3, 3)],
            ),
            ("a\nb", "a\nb", vec![(0, 3, 1, 2)]),
            (
                "# Té 😊\n\nCafé 😊 text",
                "Té 😊\nCafé 😊 text",
                vec![(0, 5, 1, 1), (6, 18, 3, 3)],
            ),
            (
                "- [x] done\n- [ ] todo\n\n~~gone~~ www.example.com\n",
                "done\ntodo\ngone www.example.com",
                vec![(0, 4, 1, 1), (5, 9, 2, 2), (10, 30, 4, 4)],
            ),
            (
                "before\n\n<div>raw</div>\n\nafter\n\n---\n\nend",
                "before\nafter\nend",
                vec![(0, 6, 1, 1), (7, 12, 5, 5), (13, 16, 9, 9)],
            ),
            (
                "[ref]: https://example.com\n\nUse [link][ref].",
                "Use link.",
                vec![(0, 9, 3, 3)],
            ),
            ("a  \nb\\\nc", "a\nb\nc", vec![(0, 5, 1, 3)]),
            (
                "1. one\n   - sub\n\n2. two",
                "one\nsub\ntwo",
                vec![(0, 3, 1, 1), (4, 7, 2, 2), (8, 11, 4, 4)],
            ),
        ];
        for (markdown, text, blocks) in cases {
            let document = reader_document(markdown);
            assert_eq!(document.text, text, "text for {markdown:?}");
            assert_eq!(
                document
                    .blocks
                    .iter()
                    .map(|block| (block.start, block.end, block.start_line, block.end_line))
                    .collect::<Vec<_>>(),
                blocks,
                "blocks for {markdown:?}"
            );
        }
    }

    #[test]
    fn similar_quote_finds_reworded_passage() {
        let source = "The deterministic passage has several important words for excerpt matching.";
        let canonical = canonicalize(source);
        let quote = json!({"exact":"The deterministic passage has several important words for excerpt matching.","prefix":"","suffix":""});
        let found = find_similar_quote(&canonical, &quote, None).unwrap();
        assert_eq!(found.start, 0);
        assert!(found.end > 20);
    }
}
