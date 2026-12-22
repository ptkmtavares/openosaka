//! The keys a mod's rule files write as literals in calls on the facts, such as `f.active("milk")`. A function that
//! never runs would hide a misspelled key until it does, so the keys written out are checked when the rules load; a key
//! computed by the function is checked when it runs.
//!
//! The functions that receive the facts are the ones a file gives to `when` or `weight`, written there or under a name
//! the file gives to one of them, and the facts are their first parameter, whatever it is called. No other call is read:
//! a mod's own function may have a parameter of any name that is something else.

use std::collections::HashSet;

/// A call of a function of the facts with a literal key.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FactKey<'a> {
    /// `active`, `worn`, `count`, `latest_is`, `repetition` or `repeated`.
    pub(crate) method: &'a str,
    pub(crate) key: &'a str,
    /// One-based.
    pub(crate) line: usize,
}

/// The methods of the facts whose first argument is a key.
const KEYED: [&str; 7] = ["active", "worn", "count", "latest_is", "repetition", "repeated", "option"];
/// The fields of a rule whose function receives the facts.
const FACT_FIELDS: [&str; 2] = ["when", "weight"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Word(&'a str),
    /// The text of a string without escapes; a string with escapes is [`Token::Other`].
    Text(&'a str),
    Mark(u8),
    Other,
}

/// The tokens of a file.
struct Source<'a>(Vec<(Token<'a>, usize)>);

impl<'a> Source<'a> {
    fn token(&self, at: usize) -> Option<Token<'a>> {
        self.0.get(at).map(|&(token, _)| token)
    }

    /// The token `back` places before `at`.
    fn before(&self, at: usize, back: usize) -> Option<Token<'a>> {
        at.checked_sub(back).and_then(|at| self.token(at))
    }

    /// The name `when` or `weight` is given at `at`, where `at` is the field: `when = name`, not `name(...)` or `a.b`.
    fn named_function(&self, at: usize) -> Option<&'a str> {
        let field = matches!(self.token(at), Some(Token::Word(word)) if FACT_FIELDS.contains(&word));
        let Some(Token::Word(name)) = self.token(at + 2) else { return None };
        let more = matches!(self.token(at + 3), Some(Token::Mark(b'(' | b'.' | b':' | b'[')));
        (field && self.token(at + 1) == Some(Token::Mark(b'=')) && !more).then_some(name)
    }

    /// Whether the `function` at `at` receives the facts: it is the value of a field of [`FACT_FIELDS`], or has a name
    /// that `named` holds.
    fn receives_facts(&self, at: usize, named: &HashSet<&str>) -> bool {
        let assigned = self.before(at, 1) == Some(Token::Mark(b'='));
        let target = if assigned { self.before(at, 2) } else { self.token(at + 1) };
        match target {
            Some(Token::Word(name)) => assigned && FACT_FIELDS.contains(&name) || named.contains(name),
            _ => false,
        }
    }

    /// The position of the `(` of the parameters of the `function` at `at`.
    fn parameters(&self, at: usize) -> Option<usize> {
        (at + 1..self.0.len()).find(|&at| self.token(at) == Some(Token::Mark(b'(')))
    }

    /// Whether the parameters of the `function` at `at` have one called `name`.
    fn takes(&self, at: usize, name: &str) -> bool {
        self.parameters(at).is_some_and(|open| {
            (open + 1..self.0.len())
                .map_while(|at| self.token(at).filter(|&token| token != Token::Mark(b')')))
                .any(|token| token == Token::Word(name))
        })
    }

    /// Whether the `if` at `at` starts a statement, which an `end` closes; an `if` expression has none.
    fn statement_if(&self, at: usize) -> bool {
        match self.before(at, 1) {
            Some(Token::Mark(mark)) => matches!(mark, b')' | b']' | b'}' | b';'),
            Some(Token::Word(word)) => !matches!(word, "return" | "and" | "or" | "not" | "in"),
            _ => true,
        }
    }

    /// Adds to `found` the keys the function at `at` writes in calls on its first parameter, up to its `end`.
    fn keys_of(&self, at: usize, found: &mut Vec<FactKey<'a>>) {
        let Some(open) = self.parameters(at) else { return };
        let Some(Token::Word(facts)) = self.token(open + 1) else { return };
        // The blocks that wait for their `end`, and the depth of a nested function that has its own `facts`.
        let mut depth = 1;
        let mut shadowed = None;
        for at in open + 2..self.0.len() {
            match self.token(at) {
                Some(Token::Word("function")) => {
                    depth += 1;
                    if shadowed.is_none() && self.takes(at, facts) {
                        shadowed = Some(depth);
                    }
                }
                Some(Token::Word("do")) => depth += 1,
                Some(Token::Word("if")) if self.statement_if(at) => depth += 1,
                Some(Token::Word("end")) => {
                    if shadowed == Some(depth) {
                        shadowed = None;
                    }
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
                // From here the name is something else.
                Some(Token::Word("local" | "for")) if self.token(at + 1) == Some(Token::Word(facts)) => return,
                Some(Token::Word(word)) if word == facts && shadowed.is_none() => found.extend(self.call(at)),
                _ => {}
            }
        }
    }

    /// The call `<facts>.<method>("key")` or `<facts>.<method> "key"` that starts at `at`.
    fn call(&self, at: usize) -> Option<FactKey<'a>> {
        // `x.f.active` is a field of another value.
        let field = matches!(self.before(at, 1), Some(Token::Mark(b'.' | b':')));
        if field || self.token(at + 1) != Some(Token::Mark(b'.')) {
            return None;
        }
        let Some(Token::Word(method)) = self.token(at + 2) else { return None };
        if !KEYED.contains(&method) {
            return None;
        }
        let key = match (self.token(at + 3), self.token(at + 4), self.token(at + 5)) {
            (Some(Token::Text(key)), _, _) => key,
            (Some(Token::Mark(b'(')), Some(Token::Text(key)), Some(Token::Mark(b')' | b','))) => key,
            _ => return None,
        };
        Some(FactKey { method, key, line: self.0[at].1 })
    }
}

/// The calls on the facts in `source` that write their key. Comments and strings are not read as code.
pub(crate) fn fact_keys(source: &str) -> Vec<FactKey<'_>> {
    let source = Source(tokens(source));
    let named: HashSet<&str> = (0..source.0.len()).filter_map(|at| source.named_function(at)).collect();
    let mut found = Vec::new();
    for at in 0..source.0.len() {
        if source.token(at) == Some(Token::Word("function")) && source.receives_facts(at, &named) {
            source.keys_of(at, &mut found);
        }
    }
    found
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

    fn found(source: &str) -> Vec<(&str, &str, usize)> {
        fact_keys(source).into_iter().map(|key| (key.method, key.key, key.line)).collect()
    }

    #[test]
    fn literal_keys_are_read_from_code_only() {
        let source = r#"x = { when = function(f) -- f.active("comment")
--[[ f.active("block") ]] local note = "f.active('text')"
local a = f.active("one") or f.latest_is 'two'
local long = [==[ ] f.active("long") ]==]
x.f.active("field") f.active(name) f.active("a" .. "b") f.draw("stream")
return f
  .repeated("three", 100) + f.repetition("four") end }"#;
        assert_eq!(
            found(source),
            [("active", "one", 3), ("latest_is", "two", 3), ("repeated", "three", 6), ("repetition", "four", 7)]
        );
    }

    #[test]
    fn literal_keys_follow_the_parameter_of_a_function_of_the_facts() {
        let cases: &[(&str, &[&str])] = &[
            ("r = { when = function(facts) return facts.active(\"a\") end }", &["a"]),
            ("r = { weight = function(w) if w.hour > 1 then return w.repetition(\"a\") end return 1 end }", &["a"]),
            ("local function cond(g) return g.active(\"a\") end r = { when = cond }", &["a"]),
            ("cond = function(g) return g.active(\"a\") end r = { when = cond, key = 1 }", &["a"]),
            // A helper's own `f`, and a `function` that only shares the name, are something else.
            ("local function mine(f) return f.active(\"own\") end", &[]),
            ("r = { when = function(f) return true end } local function mine(f) f.active(\"own\") end", &[]),
            (
                "r = { when = function(f) local x = if f.hour > 1 then 1 else 2 return x > 1 end } f.active(\"own\")",
                &[],
            ),
            (
                "r = { when = function(f) local function own(f) return f.active(\"own\") end return f.active(\"a\") end }",
                &["a"],
            ),
            ("r = { when = function(f) for _, v in ipairs(l) do local f = v f.active(\"own\") end end }", &[]),
            ("r = { run = function(a) a.active(\"own\") end }", &[]),
        ];
        for (source, keys) in cases {
            assert_eq!(found(source).iter().map(|&(_, key, _)| key).collect::<Vec<_>>(), *keys, "{source}");
        }
    }
}
