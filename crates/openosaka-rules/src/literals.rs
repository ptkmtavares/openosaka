//! The keys a mod's rule files write as literals in calls on the facts, such as `f.active("milk")`. A function that
//! never runs would hide a misspelled key until it does, so the keys written out are checked when the rules load; a key
//! computed by the function is checked when it runs.

/// A call of a function of the facts with a literal key.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FactKey<'a> {
    /// `active`, `latest_is`, `repetition` or `repeated`.
    pub(crate) method: &'a str,
    pub(crate) key: &'a str,
    /// One-based.
    pub(crate) line: usize,
}

/// The methods of `f` whose first argument is a key.
const KEYED: [&str; 4] = ["active", "latest_is", "repetition", "repeated"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Word(&'a str),
    /// The text of a string without escapes; a string with escapes is [`Token::Other`].
    Text(&'a str),
    Mark(u8),
    Other,
}

/// The calls `f.<method>("key")` and `f.<method> "key"` of `source`, in order. Comments and strings are not read as code.
pub(crate) fn fact_keys(source: &str) -> impl Iterator<Item = FactKey<'_>> {
    let tokens = tokens(source);
    (0..tokens.len()).filter_map(move |at| {
        let token = |offset: usize| tokens.get(at + offset).map(|&(token, _)| token);
        // `x.f.active` is a field of another value.
        let field = at > 0 && matches!(tokens[at - 1].0, Token::Mark(b'.' | b':'));
        if field || token(0) != Some(Token::Word("f")) || token(1) != Some(Token::Mark(b'.')) {
            return None;
        }
        let Some(Token::Word(method)) = token(2) else { return None };
        if !KEYED.contains(&method) {
            return None;
        }
        let key = match (token(3), token(4), token(5)) {
            (Some(Token::Text(key)), _, _) => key,
            (Some(Token::Mark(b'(')), Some(Token::Text(key)), Some(Token::Mark(b')' | b','))) => key,
            _ => return None,
        };
        Some(FactKey { method, key, line: tokens[at].1 })
    })
}

/// The tokens of Luau text with the line of each, as far as finding the calls needs them.
fn tokens(source: &str) -> Vec<(Token<'_>, usize)> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    let mut line = 1;
    while let Some(&byte) = bytes.get(at) {
        let start = at;
        let token = match byte {
            b'\n' => {
                line += 1;
                at += 1;
                None
            }
            b'-' if bytes.get(at + 1) == Some(&b'-') => {
                at = match long_string(bytes, at + 2) {
                    Some((_, end)) => end,
                    None => bytes[at..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |n| at + n),
                };
                None
            }
            b'[' => match long_string(bytes, at) {
                Some((content, end)) => {
                    at = end;
                    Some(Token::Text(&source[content.0..content.1]))
                }
                None => {
                    at += 1;
                    Some(Token::Mark(byte))
                }
            },
            b'"' | b'\'' | b'`' => {
                let mut escaped = false;
                at += 1;
                while let Some(&next) = bytes.get(at) {
                    if next == byte || (next == b'\n' && byte != b'`') {
                        break;
                    }
                    if next == b'\\' {
                        escaped = true;
                        at += 1;
                    }
                    at += 1;
                }
                let end = at.min(bytes.len());
                at = end + 1;
                Some(if escaped { Token::Other } else { Token::Text(&source[start + 1..end]) })
            }
            _ if byte.is_ascii_alphanumeric() || byte == b'_' => {
                while bytes.get(at).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
                    at += 1;
                }
                Some(Token::Word(&source[start..at]))
            }
            _ => {
                at += 1;
                (!byte.is_ascii_whitespace()).then_some(Token::Mark(byte))
            }
        };
        let token_line = line;
        line += bytes[start..at.min(bytes.len())].iter().skip(1).filter(|&&b| b == b'\n').count();
        if let Some(token) = token {
            tokens.push((token, token_line));
        }
    }
    tokens
}

/// The long bracket that starts at `at` (`[[`, `[==[`): the range of its text and the position after it.
fn long_string(bytes: &[u8], at: usize) -> Option<((usize, usize), usize)> {
    if bytes.get(at) != Some(&b'[') {
        return None;
    }
    let level = bytes[at + 1..].iter().take_while(|&&b| b == b'=').count();
    if bytes.get(at + 1 + level) != Some(&b'[') {
        return None;
    }
    let content = at + level + 2;
    let closes = |end: usize| {
        bytes[end] == b']'
            && bytes.get(end + 1 + level) == Some(&b']')
            && bytes.get(end + 1..end + 1 + level).is_some_and(|equals| equals.iter().all(|&b| b == b'='))
    };
    match (content..bytes.len()).find(|&end| closes(end)) {
        Some(end) => Some(((content, end), end + level + 2)),
        None => Some(((content, bytes.len()), bytes.len())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_keys_are_read_from_code_only() {
        let source = r#"-- f.active("comment")
--[[ f.active("block") ]] local note = "f.active('text')"
local a = f.active("one") or f.latest_is 'two'
local long = [==[ ] f.active("long") ]==]
x.f.active("field") f.active(name) f.active("a" .. "b") f.draw("stream")
return f
  .repeated("three", 100) + f.repetition("four")"#;
        let found: Vec<_> = fact_keys(source).map(|key| (key.method, key.key, key.line)).collect();
        assert_eq!(
            found,
            [("active", "one", 3), ("latest_is", "two", 3), ("repeated", "three", 6), ("repetition", "four", 7)]
        );
    }
}
