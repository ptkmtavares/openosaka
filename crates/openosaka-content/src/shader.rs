//! The WGSL fragment shaders of a mod (`shaders/<mod>--<slug>.wgsl`, documented in `docs/modding/Shaders.md`).
//! An author writes `fn effect(in: Effect) -> vec4<f32>` and its helpers; the renderer adds the structs, the helpers
//! it offers, the bindings and the entry points. The source is checked here as text; whether it compiles is only known
//! on the GPU that draws it. Not in the original.

use crate::{ContentError, Result};

/// Largest source of one shader, in bytes.
pub const MAX_SHADER_BYTES: usize = 64 * 1024;
/// Most shaders in one mod.
pub const MAX_SHADERS: usize = 16;
/// Most textures a material hands its shader beside its own (`map1` and `map2`).
pub const MAX_MATERIAL_MAPS: usize = 2;
/// The function that gives a shader an outline, and the constant with its width, which it needs.
const OUTLINE_FUNCTION: &str = "outline";
/// The width of the outline in room units.
const OUTLINE_WIDTH: &str = "OUTLINE_WIDTH";

/// Deepest nesting of `()`, `[]` and `{}`.
pub const MAX_NESTING: usize = 32;
/// Most operators in one statement (between `;`, `{` and `}`), counting `(`, `[` and `.`.
pub const MAX_OPERATORS: usize = 256;
/// Most `else` in one shader.
pub const MAX_ELSE: usize = 64;
/// Most declarations at module scope (functions, constants, variables, structs and aliases).
pub const MAX_DECLARATIONS: usize = 256;

/// The names WGSL declares (its functions and types): one an author declared again at module scope would replace the one
/// the game's own code calls. Aliases such as `vec3f` follow [`is_predeclared_alias`].
const PREDECLARED: &[&str] = &[
    // Types.
    "array",
    "atomic",
    "bool",
    "f16",
    "f32",
    "i32",
    "u32",
    "ptr",
    "sampler",
    "sampler_comparison",
    "texture_1d",
    "texture_2d",
    "texture_2d_array",
    "texture_3d",
    "texture_cube",
    "texture_cube_array",
    "texture_external",
    "texture_multisampled_2d",
    "texture_depth_2d",
    "texture_depth_2d_array",
    "texture_depth_cube",
    "texture_depth_cube_array",
    "texture_depth_multisampled_2d",
    "texture_storage_1d",
    "texture_storage_2d",
    "texture_storage_2d_array",
    "texture_storage_3d",
    "vec2",
    "vec3",
    "vec4",
    "mat2x2",
    "mat2x3",
    "mat2x4",
    "mat3x2",
    "mat3x3",
    "mat3x4",
    "mat4x2",
    "mat4x3",
    "mat4x4",
    // Functions.
    "abs",
    "acos",
    "acosh",
    "all",
    "any",
    "arrayLength",
    "asin",
    "asinh",
    "atan",
    "atan2",
    "atanh",
    "bitcast",
    "ceil",
    "clamp",
    "cos",
    "cosh",
    "countLeadingZeros",
    "countOneBits",
    "countTrailingZeros",
    "cross",
    "degrees",
    "determinant",
    "distance",
    "dot",
    "dot4I8Packed",
    "dot4U8Packed",
    "dpdx",
    "dpdxCoarse",
    "dpdxFine",
    "dpdy",
    "dpdyCoarse",
    "dpdyFine",
    "exp",
    "exp2",
    "extractBits",
    "faceForward",
    "firstLeadingBit",
    "firstTrailingBit",
    "floor",
    "fma",
    "fract",
    "frexp",
    "fwidth",
    "fwidthCoarse",
    "fwidthFine",
    "insertBits",
    "inverseSqrt",
    "ldexp",
    "length",
    "log",
    "log2",
    "max",
    "min",
    "mix",
    "modf",
    "normalize",
    "pack2x16float",
    "pack2x16snorm",
    "pack2x16unorm",
    "pack4x8snorm",
    "pack4x8unorm",
    "pack4xI8",
    "pack4xI8Clamp",
    "pack4xU8",
    "pack4xU8Clamp",
    "pow",
    "quantizeToF16",
    "radians",
    "reflect",
    "refract",
    "reverseBits",
    "round",
    "saturate",
    "select",
    "sign",
    "sin",
    "sinh",
    "smoothstep",
    "sqrt",
    "step",
    "tan",
    "tanh",
    "textureDimensions",
    "textureGather",
    "textureGatherCompare",
    "textureLoad",
    "textureNumLayers",
    "textureNumLevels",
    "textureNumSamples",
    "textureSample",
    "textureSampleBaseClampToEdge",
    "textureSampleBias",
    "textureSampleCompare",
    "textureSampleCompareLevel",
    "textureSampleGrad",
    "textureSampleLevel",
    "textureStore",
    "transpose",
    "trunc",
    "unpack2x16float",
    "unpack2x16snorm",
    "unpack2x16unorm",
    "unpack4x8snorm",
    "unpack4x8unorm",
    "unpack4xI8",
    "unpack4xU8",
];

/// Whether `name` is a predeclared vector or matrix alias: `vec3f`, `mat4x4h`.
fn is_predeclared_alias(name: &str) -> bool {
    let Some((base, suffix)) = name.split_at_checked(name.len().saturating_sub(1)) else { return false };
    match suffix {
        "f" | "h" => base.starts_with("mat") && PREDECLARED.contains(&base) || matches!(base, "vec2" | "vec3" | "vec4"),
        "i" | "u" => matches!(base, "vec2" | "vec3" | "vec4"),
        _ => false,
    }
}

/// Whether an author may not declare `name` at module scope.
pub fn is_predeclared(name: &str) -> bool {
    PREDECLARED.contains(&name) || is_predeclared_alias(name)
}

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

/// The logical names of a material's `maps`, each written `textures/<name>`; `here` names the material in the errors.
///
/// # Errors
/// [`ContentError::Contract`] for more than [`MAX_MATERIAL_MAPS`] and for a name of another form.
pub fn parse_maps(here: &str, maps: &[impl AsRef<str>]) -> Result<Vec<String>> {
    if maps.len() > MAX_MATERIAL_MAPS {
        return Err(ContentError::Contract(format!("{here}: maps may name at most {MAX_MATERIAL_MAPS} textures")));
    }
    maps.iter()
        .map(|map| match map.as_ref().strip_prefix("textures/") {
            Some(name) if !name.is_empty() && !name.contains(['/', '\\']) => Ok(name.to_owned()),
            _ => Err(ContentError::Contract(format!("{here}: map {:?} must be `textures/<name>`", map.as_ref()))),
        })
        .collect()
}

/// Whether `source`, which [`check_shader_source`] took, draws an outline round its material.
pub fn has_outline(source: &str) -> bool {
    declares(source, "fn", OUTLINE_FUNCTION)
}

/// Whether `source` declares `name` with `keyword`, outside comments.
fn declares(source: &str, keyword: &str, name: &str) -> bool {
    let mut previous = "";
    Tokens { rest: source }.any(|token| std::mem::replace(&mut previous, token) == keyword && token == name)
}

/// Checks an author's source: at most [`MAX_SHADER_BYTES`], no binding and no entry point of its own, a function named
/// `effect`, `const OUTLINE_WIDTH` beside a function named `outline`, no module-scope declaration of a
/// [predeclared](is_predeclared) name, and nesting within [`MAX_NESTING`], [`MAX_OPERATORS`], [`MAX_ELSE`] and
/// [`MAX_DECLARATIONS`]. `label` names the file in the errors.
///
/// The last four bound how deep the GPU compiler recurses over the text: a shader past what its stack holds would end
/// the game instead of failing.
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
    let (mut nesting, mut braces, mut operators, mut elses, mut declarations) = (0usize, 0usize, 0usize, 0, 0);
    // At module scope, after a keyword that declares, and inside the `<...>` of a `var`.
    let (mut declaring, mut template) = (false, 0usize);
    for token in (Tokens { rest: source }) {
        if previous == "@" && REFUSED_ATTRIBUTES.contains(&token) {
            return Err(fail(format!(
                "`@{token}` is not allowed: the game declares the bindings and entry points itself, so write only \
                 `fn effect(in: Effect) -> vec4<f32>` and its helpers"
            )));
        }
        has_effect |= previous == "fn" && token == "effect";
        previous = token;
        match token {
            "(" | "[" | "{" => {
                nesting += 1;
                if nesting > MAX_NESTING {
                    return Err(fail(format!("brackets may nest at most {MAX_NESTING} deep")));
                }
            }
            ")" | "]" | "}" => nesting = nesting.saturating_sub(1),
            _ => {}
        }
        match token {
            ";" | "{" | "}" => operators = 0,
            "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "!" | "~" | "<" | ">" | "=" | "." | "[" | "(" => {
                operators += 1;
                if operators > MAX_OPERATORS {
                    return Err(fail(format!(
                        "a statement may have at most {MAX_OPERATORS} operators, `(`, `[` and `.`: split it with `let`"
                    )));
                }
            }
            "else" => {
                elses += 1;
                if elses > MAX_ELSE {
                    return Err(fail(format!("a shader may have at most {MAX_ELSE} `else`")));
                }
            }
            _ => {}
        }
        match token {
            "{" => braces += 1,
            "}" => braces = braces.saturating_sub(1),
            "fn" | "struct" | "const" | "var" | "override" | "alias" if braces == 0 => declaring = true,
            "<" if declaring => template += 1,
            ">" if declaring => template = template.saturating_sub(1),
            _ if declaring && template == 0 && token.starts_with(is_word) => {
                declaring = false;
                declarations += 1;
                if declarations > MAX_DECLARATIONS {
                    return Err(fail(format!(
                        "a shader may declare at most {MAX_DECLARATIONS} things at module scope"
                    )));
                }
                if is_predeclared(token) {
                    return Err(fail(format!(
                        "`{token}` is a name of WGSL, which the game's code uses: give it another name"
                    )));
                }
            }
            _ => {}
        }
    }
    if !has_effect {
        return Err(fail("no `fn effect(in: Effect) -> vec4<f32>`".into()));
    }
    if has_outline(source) && !declares(source, "const", OUTLINE_WIDTH) {
        return Err(fail(format!(
            "`fn {OUTLINE_FUNCTION}` needs `const {OUTLINE_WIDTH}: f32`, the width of the line in room units"
        )));
    }
    Ok(())
}

/// The line breaks of WGSL, which end a `//` comment.
const LINE_BREAKS: [char; 7] = ['\n', '\u{b}', '\u{c}', '\r', '\u{85}', '\u{2028}', '\u{2029}'];

/// The blankspace of WGSL: a space, a tab, the line breaks and the two direction marks.
fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{200e}' | '\u{200f}') || LINE_BREAKS.contains(&c)
}

fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// The identifiers, numbers and punctuation of WGSL text, comments skipped (block comments nest).
struct Tokens<'a> {
    rest: &'a str,
}

impl<'a> Iterator for Tokens<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        loop {
            self.rest = self.rest.trim_start_matches(is_blank);
            if let Some(line) = self.rest.strip_prefix("//") {
                self.rest = line.find(LINE_BREAKS).map_or("", |end| &line[end..]);
                continue;
            }
            if self.rest.starts_with("/*") {
                self.skip_block();
                continue;
            }
            break;
        }
        let first = self.rest.chars().next()?;
        // A number keeps its `.`, which is no member access.
        let part = |c: char| is_word(c) || (c == '.' && first.is_ascii_digit());
        let length =
            if is_word(first) { self.rest.find(|c| !part(c)).unwrap_or(self.rest.len()) } else { first.len_utf8() };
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
            (
                format!("{EFFECT} // const OUTLINE_WIDTH\nfn outline(in: Effect) -> vec4<f32> {{ return in.color; }}"),
                "needs `const OUTLINE_WIDTH: f32`",
            ),
            (format!("{EFFECT}\n//{}", "x".repeat(MAX_SHADER_BYTES)), "at most 65536 bytes"),
        ] {
            let error = check(&source).expect_err("refused");
            assert!(error.contains("shaders/a--b.wgsl: ") && error.contains(said), "{error}");
        }
    }

    #[test]
    fn a_shader_that_would_nest_the_compiler_too_deep_or_redeclare_a_wgsl_name_is_refused() {
        let check = |source: String| check_shader_source("shaders/a--b.wgsl", &source).map_err(|e| e.to_string());
        let body = |body: &str| format!("fn effect(in: Effect) -> vec4<f32> {{ {body} return in.color; }}");
        for (source, said) in [
            (body(&format!("let y = 1{};", "+1".repeat(30_000))), "at most 256 operators"),
            (body(&format!("let y = {}1{};", "(".repeat(100), ")".repeat(100))), "nest at most 32"),
            (body(&"if true { } else ".repeat(100)), "at most 64 `else`"),
            (body("") + &"const a = 1;".repeat(300), "at most 256 things"),
        ] {
            let error = check(source).expect_err("refused");
            assert!(error.contains(said), "{error}");
        }
        for name in ["min", "length", "vec3f", "mat4x4h", "f32", "textureSample"] {
            for declaration in [format!("fn {name}() {{}}"), format!("var<private> {name}: f32;")] {
                let error = check(format!("{declaration} {EFFECT}")).expect_err("refused");
                assert!(error.contains(&format!("`{name}` is a name of WGSL")), "{error}");
            }
        }
        // Locals and members may take those names; long flat lists and several statements are not deep.
        let fine = body(&format!(
            "let min = 1.5; let mix = min * 0.5; let w = array<f32, 200>({});",
            vec!["0.25"; 200].join(", ")
        ));
        assert_eq!(check(format!("struct P {{ length: f32 }} {fine}")), Ok(()));
    }

    #[test]
    fn comments_end_and_words_split_where_wgsl_says() {
        let check = |source: String| check_shader_source("shaders/a--b.wgsl", &source);
        for blank in ['\u{b}', '\u{c}', '\u{85}', '\u{200e}', '\u{200f}', '\u{2028}', '\u{2029}'] {
            let split = format!("@{blank}fragment fn main() {{}}\n{EFFECT}");
            assert!(check(split).is_err(), "{blank:?} between `@` and the attribute");
            if LINE_BREAKS.contains(&blank) {
                let after = format!("// x{blank}@fragment fn main() {{}}\n{EFFECT}");
                assert!(check(after).is_err(), "{blank:?} ends the comment");
            }
        }
    }

    #[test]
    fn a_shader_belongs_to_the_mod_its_name_starts_with() {
        assert!(is_shader_name("neon--flash", "neon"));
        for name in ["neon-flash", "neon--", "neon--Flash", "other--flash", "neonsign--flash"] {
            assert!(!is_shader_name(name, "neon"), "{name}");
        }
    }
}
