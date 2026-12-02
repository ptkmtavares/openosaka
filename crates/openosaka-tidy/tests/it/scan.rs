//! Lexical scanning of Rust source for the policy checks: one pass over the whole text that tells code from comments,
//! string literals (plain, byte and raw, across lines) and character literals, so no check mistakes a quoted `{` or a
//! commented `#[cfg(test)]` for code.

/// What a stretch of source is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Code,
    Comment,
    /// A string literal; its span covers the quotes (and the `r#` and `#` of a raw one).
    Str,
    Char,
}

/// A stretch of source with its byte offset.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Span<'a> {
    pub(crate) kind: Kind,
    pub(crate) start: usize,
    pub(crate) text: &'a str,
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The end of the block comment that opens at `from`; block comments nest.
fn block_comment_end(bytes: &[u8], from: usize) -> usize {
    let (mut depth, mut at) = (0_usize, from);
    while at < bytes.len() {
        match (bytes[at], bytes.get(at + 1)) {
            (b'/', Some(b'*')) => {
                depth += 1;
                at += 2;
            }
            (b'*', Some(b'/')) => {
                depth -= 1;
                at += 2;
                if depth == 0 {
                    return at;
                }
            }
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The end of the plain string literal whose opening quote is at `quote`.
fn string_end(bytes: &[u8], quote: usize) -> usize {
    let mut at = quote + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The end of the raw string literal (`r"`, `r#"`, `br##"`) that starts at `at`, or `None` when `at` does not start one.
fn raw_string_end(bytes: &[u8], at: usize) -> Option<usize> {
    if at > 0 && is_identifier_byte(bytes[at - 1]) {
        return None;
    }
    let mut cursor = at + usize::from(bytes[at] == b'b');
    if bytes.get(cursor) != Some(&b'r') {
        return None;
    }
    cursor += 1;
    let hashes = bytes[cursor..].iter().take_while(|byte| **byte == b'#').count();
    cursor += hashes;
    if bytes.get(cursor) != Some(&b'"') {
        return None;
    }
    cursor += 1;
    while cursor < bytes.len() {
        if bytes[cursor] == b'"' && bytes[cursor + 1..].iter().take_while(|byte| **byte == b'#').count() >= hashes {
            return Some(cursor + 1 + hashes);
        }
        cursor += 1;
    }
    Some(bytes.len())
}

/// The end of the character literal whose opening quote is at `quote`, or `None` for a lifetime.
fn char_end(text: &str, quote: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(quote + 1) == Some(&b'\\') {
        let close = bytes.get(quote + 3..)?.iter().position(|byte| *byte == b'\'')?;
        return Some(quote + 3 + close + 1);
    }
    let first = text[quote + 1..].chars().next()?;
    let end = quote + 1 + first.len_utf8();
    (bytes.get(end) == Some(&b'\'')).then_some(end + 1)
}

/// Every stretch of `text` in order, comments, literals and code alike; together they cover the text.
pub(crate) fn spans(text: &str) -> Vec<Span<'_>> {
    let bytes = text.as_bytes();
    let mut spans = vec![];
    let (mut code_from, mut at) = (0, 0);
    while at < bytes.len() {
        let token = match (bytes[at], bytes.get(at + 1)) {
            (b'/', Some(b'/')) => Some((
                Kind::Comment,
                bytes[at..].iter().position(|byte| *byte == b'\n').map_or(bytes.len(), |end| at + end),
            )),
            (b'/', Some(b'*')) => Some((Kind::Comment, block_comment_end(bytes, at))),
            (b'"', _) => Some((Kind::Str, string_end(bytes, at))),
            (b'r' | b'b', _) => raw_string_end(bytes, at).map(|end| (Kind::Str, end)),
            (b'\'', _) => char_end(text, at).map(|end| (Kind::Char, end)),
            _ => None,
        };
        let Some((kind, end)) = token else {
            at += 1;
            continue;
        };
        if code_from < at {
            spans.push(Span { kind: Kind::Code, start: code_from, text: &text[code_from..at] });
        }
        spans.push(Span { kind, start: at, text: &text[at..end] });
        (code_from, at) = (end, end);
    }
    if code_from < bytes.len() {
        spans.push(Span { kind: Kind::Code, start: code_from, text: &text[code_from..] });
    }
    spans
}

/// `text` with every comment and literal blanked to spaces; line breaks and byte offsets stay, so a line or offset of the
/// result is that of `text`.
pub(crate) fn masked(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for span in spans(text) {
        if span.kind == Kind::Code {
            out.push_str(span.text);
        } else {
            for c in span.text.chars() {
                out.extend(std::iter::repeat_n(if c == '\n' { '\n' } else { ' ' }, c.len_utf8()));
            }
        }
    }
    out
}

/// The content of a string literal span: between its quotes, the `r#` and `#` of a raw one cut off.
pub(crate) fn string_content(literal: &str) -> &str {
    let inner = literal.trim_start_matches(['b', 'r']).trim_matches('#');
    inner.strip_prefix('"').map_or(inner, |rest| rest.strip_suffix('"').unwrap_or(rest))
}

/// The offset of the `}` that closes the `{` at `open` in masked text.
pub(crate) fn matching_brace(masked: &str, open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (offset, byte) in masked.bytes().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(offset);
                }
            }
            _ => {}
        }
    }
    None
}

#[test]
fn the_scanner_tells_code_from_comments_and_literals() {
    fn kinds(text: &str) -> Vec<(Kind, &str)> {
        spans(text).into_iter().map(|span| (span.kind, span.text)).collect()
    }
    assert_eq!(kinds("a \"x\" b"), [(Kind::Code, "a "), (Kind::Str, "\"x\""), (Kind::Code, " b")]);
    assert_eq!(kinds("a // \"x\"\nb"), [(Kind::Code, "a "), (Kind::Comment, "// \"x\""), (Kind::Code, "\nb")]);
    assert_eq!(kinds("/* a /* \" */ b */c"), [(Kind::Comment, "/* a /* \" */ b */"), (Kind::Code, "c")]);
    assert_eq!(kinds("r#\"a \"quoted\" }\"#;"), [(Kind::Str, "r#\"a \"quoted\" }\"#"), (Kind::Code, ";")]);
    assert_eq!(kinds("\"a\nb\" c"), [(Kind::Str, "\"a\nb\""), (Kind::Code, " c")]);
    assert_eq!(
        kinds("'\"' '\\'' 'a: b"),
        [(Kind::Char, "'\"'"), (Kind::Code, " "), (Kind::Char, "'\\''"), (Kind::Code, " 'a: b")]
    );
    assert_eq!(kinds("br\"x\" b\"y\"")[0], (Kind::Str, "br\"x\""));
    assert_eq!(kinds("for_r\"x\"")[0], (Kind::Code, "for_r"), "an identifier ending in r starts no raw string");
}

#[test]
fn masking_keeps_lines_offsets_and_braces_of_code() {
    let text = "fn f() { let s = \"}\né\"; /* { */ }\n";
    let blanked = masked(text);
    assert_eq!(blanked.len(), text.len());
    assert_eq!(blanked.lines().count(), text.lines().count());
    assert_eq!(matching_brace(&blanked, blanked.find('{').expect("an opening brace")), blanked.rfind('}'));
    assert_eq!(string_content("r#\"a\"#"), "a");
    assert_eq!(string_content("\"a\""), "a");
}
