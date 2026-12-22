//! The WGSL fragment shaders of a mod (`shaders/<mod>--<slug>.wgsl`, documented in `docs/modding/Shaders.md`).
//! An author writes `fn effect(in: Effect) -> vec4<f32>` and its helpers; the renderer adds the structs, the helpers
//! it offers, the bindings and the entry points. The source is checked here as text; whether it compiles is only known
//! on the GPU that draws it. Not in the original.

use crate::{ContentError, Result};

/// Largest source of one shader, in bytes.
pub const MAX_SHADER_BYTES: usize = 64 * 1024;
/// Most shaders in one mod.
pub const MAX_SHADERS: usize = 16;

/// Attributes that declare a binding or an entry point, which only the renderer writes.
const REFUSED_ATTRIBUTES: [&str; 5] = ["binding", "group", "vertex", "fragment", "compute"];

/// One shader of a built layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModShader {
    /// `<mod>--<slug>`: what a material and a `screen_effect` rule name.
    pub name: String,
    /// The mod that owns it.
    pub mod_id: String,
    /// The author's WGSL.
    pub source: String,
}

/// Whether `name` is `<owner>--<slug>` for the mod `owner`.
pub fn is_shader_name(name: &str, owner: &str) -> bool {
    name.strip_prefix(owner).and_then(|rest| rest.strip_prefix("--")).is_some_and(crate::is_valid_slug)
}

/// Checks an author's source: at most [`MAX_SHADER_BYTES`], no binding and no entry point of its own, and a function
/// named `effect`. `label` names the file in the errors.
///
/// # Errors
/// [`ContentError::Contract`] for a source that breaks one of these.
pub fn check_shader_source(label: &str, source: &str) -> Result<()> {
    let fail = |what: String| ContentError::Contract(format!("{label}: {what}"));
    if source.len() > MAX_SHADER_BYTES {
        return Err(fail(format!("a shader may have at most {MAX_SHADER_BYTES} bytes")));
    }
    let mut has_effect = false;
    let mut previous = "";
    for token in (Tokens { rest: source }) {
        if previous == "@" && REFUSED_ATTRIBUTES.contains(&token) {
            return Err(fail(format!(
                "`@{token}` is not allowed: the game declares the bindings and entry points itself, so write only \
                 `fn effect(in: Effect) -> vec4<f32>` and its helpers"
            )));
        }
        has_effect |= previous == "fn" && token == "effect";
        previous = token;
    }
    if !has_effect {
        return Err(fail("no `fn effect(in: Effect) -> vec4<f32>`".into()));
    }
    Ok(())
}

/// The identifiers, numbers and punctuation of WGSL text, comments skipped (block comments nest).
struct Tokens<'a> {
    rest: &'a str,
}

impl<'a> Iterator for Tokens<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        loop {
            self.rest = self.rest.trim_start();
            if let Some(line) = self.rest.strip_prefix("//") {
                self.rest = line.find(['\n', '\r']).map_or("", |end| &line[end..]);
                continue;
            }
            if self.rest.starts_with("/*") {
                self.skip_block();
                continue;
            }
            break;
        }
        let first = self.rest.chars().next()?;
        let word = |c: char| c == '_' || c.is_alphanumeric();
        let length =
            if word(first) { self.rest.find(|c| !word(c)).unwrap_or(self.rest.len()) } else { first.len_utf8() };
        let (token, rest) = self.rest.split_at(length);
        self.rest = rest;
        Some(token)
    }
}

impl Tokens<'_> {
    /// Past the block comment at the start of `rest`, and every one nested in it; an unclosed one takes the rest.
    fn skip_block(&mut self) {
        let mut depth = 0usize;
        let bytes = self.rest.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            match (bytes[at], bytes.get(at + 1)) {
                (b'/', Some(b'*')) => depth += 1,
                (b'*', Some(b'/')) => depth -= 1,
                _ => {
                    at += 1;
                    continue;
                }
            }
            at += 2;
            if depth == 0 {
                // Both bytes of `*/` are ASCII, so `at` is a character boundary.
                self.rest = &self.rest[at..];
                return;
            }
        }
        self.rest = "";
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EFFECT: &str = "fn effect(in: Effect) -> vec4<f32> { return in.color; }";

    #[test]
    fn only_an_effect_with_no_bindings_or_entry_points_is_taken() {
        let check = |source: &str| check_shader_source("shaders/a--b.wgsl", source).map_err(|e| e.to_string());
        assert_eq!(check(EFFECT), Ok(()));
        assert_eq!(check(&format!("/* @binding /* nested */ @group */ // @fragment\n{EFFECT}")), Ok(()));
        for (source, said) in [
            (format!("@group(0) @binding(0) var t: texture_2d<f32>;\n{EFFECT}"), "`@group`"),
            (format!("@ /* */ binding(1) var s: sampler;\n{EFFECT}"), "`@binding`"),
            (format!("@fragment fn main() {{}}\n{EFFECT}"), "`@fragment`"),
            (format!("@vertex fn main() {{}}\n{EFFECT}"), "`@vertex`"),
            (format!("@compute @workgroup_size(1) fn main() {{}}\n{EFFECT}"), "`@compute`"),
            ("fn effects() {}".into(), "no `fn effect("),
            (format!("/* {EFFECT} */"), "no `fn effect("),
            (format!("{EFFECT}\n//{}", "x".repeat(MAX_SHADER_BYTES)), "at most 65536 bytes"),
        ] {
            let error = check(&source).expect_err("refused");
            assert!(error.contains("shaders/a--b.wgsl: ") && error.contains(said), "{error}");
        }
    }

    #[test]
    fn a_shader_belongs_to_the_mod_its_name_starts_with() {
        assert!(is_shader_name("fest--flash", "fest"));
        for name in ["fest-flash", "fest--", "fest--Flash", "other--flash", "festival--flash"] {
            assert!(!is_shader_name(name, "fest"), "{name}");
        }
    }
}
