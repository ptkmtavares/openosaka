//! Typed errors in the `pub` signatures of every library.

use crate::scan::{masked, matching_brace};
use crate::support::{fail_on, manifests, relative, sources};

/// The crates whose `pub` signatures may report `String` or boxed errors: the binaries report to a person, and this
/// crate has no library code. Every other crate is a library and returns typed errors.
const NOT_LIBRARIES: &[&str] = &["openosaka-app", "openosaka-tidy", "openosaka-wallpaper"];

/// The `fn` qualifiers that may precede `fn` in a signature.
const FUNCTION_STARTS: &[&str] =
    &["fn ", "const fn ", "unsafe fn ", "async fn ", "const unsafe fn ", "async unsafe fn "];

/// Whether `byte` closes a `<`: any `>` but the one of a `->` arrow.
fn closes_angle(text: &str, index: usize) -> bool {
    text.as_bytes()[index] == b'>' && (index == 0 || text.as_bytes()[index - 1] != b'-')
}

/// The return type of the `fn` signature `signature` (`pub fn name<..>(..) -> Ret`), or `None` when it returns `()`.
/// The parameter list is the first parenthesis group outside the generics.
fn return_type(signature: &str) -> Option<&str> {
    let (mut angle, mut paren) = (0_usize, 0_usize);
    for (index, byte) in signature.bytes().enumerate() {
        match byte {
            b'<' => angle += 1,
            b'>' if closes_angle(signature, index) => angle = angle.saturating_sub(1),
            b'(' if angle == 0 => paren += 1,
            b')' if angle == 0 => {
                paren = paren.saturating_sub(1);
                if paren == 0 {
                    let rest = signature[index + 1..].trim_start().strip_prefix("->")?;
                    return Some(rest.split(" where ").next().unwrap_or(rest).trim());
                }
            }
            _ => {}
        }
    }
    None
}

/// The arguments of the generic list that opens right after `open` in `text`, split at the top-level commas.
fn generic_arguments(text: &str, open: usize) -> Vec<&str> {
    let (mut depth, mut from) = (1_usize, open);
    let mut arguments = vec![];
    for (offset, byte) in text[open..].bytes().enumerate() {
        let index = open + offset;
        match byte {
            b'<' | b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'>' if closes_angle(text, index) => {
                depth -= 1;
                if depth == 0 {
                    arguments.push(text[from..index].trim());
                    return arguments;
                }
            }
            b',' if depth == 1 => {
                arguments.push(text[from..index].trim());
                from = index + 1;
            }
            _ => {}
        }
    }
    arguments
}

/// Whether `ty` is owned text: `String` or `Cow<str>`.
fn is_owned_text(ty: &str) -> bool {
    let ty = ty.trim();
    let cow_str = ["Cow<", "std::borrow::Cow<", "alloc::borrow::Cow<"]
        .iter()
        .any(|start| ty.strip_prefix(start).is_some_and(|rest| rest.trim_end_matches('>').trim().ends_with("str")));
    cow_str || matches!(ty, "String" | "std::string::String" | "alloc::string::String")
}

/// Whether `ty` is an error that is text or a trait object: owned text, `&str`, `Box<dyn ..>`, or a tuple holding one.
fn is_untyped_error_type(ty: &str) -> bool {
    let ty = ty.trim();
    if let Some(tuple) = ty.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')) {
        return generic_arguments(&format!("{tuple}>"), 0).iter().any(|element| is_untyped_error_type(element));
    }
    let borrowed_str = ty.strip_prefix('&').is_some_and(|rest| {
        let rest = rest.trim_start();
        let rest = rest
            .strip_prefix('\'')
            .map_or(rest, |lifetime| lifetime.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_'));
        rest.trim() == "str"
    });
    is_owned_text(ty) || borrowed_str || ty.starts_with("Box<dyn ")
}

/// Whether a returned type reports its error as text or as a trait object: any `Result<_, E>` with such an `E`, or a
/// bare boxed error.
fn is_untyped_error(returned: &str) -> bool {
    let mut results = returned.match_indices("Result<").filter(|(index, _)| {
        returned[..*index].chars().next_back().is_none_or(|before| !(before.is_alphanumeric() || before == '_'))
    });
    results.any(|(index, found)| {
        let arguments = generic_arguments(returned, index + found.len());
        arguments.len() == 2 && is_untyped_error_type(arguments[1])
    }) || returned.contains("Box<dyn Error")
        || returned.contains("Box<dyn std::error::Error")
        || returned.contains("Box<dyn core::error::Error")
}

/// The signature that starts at line `index` of `lines`: up to its body or its semicolon, on one line.
fn signature_from(lines: &[&str], index: usize) -> String {
    let mut signature = String::new();
    for part in &lines[index..] {
        signature.push_str(part.trim());
        signature.push(' ');
        if part.contains('{') || part.trim_end().ends_with(';') {
            break;
        }
    }
    signature.split(['{', ';']).next().unwrap_or_default().trim().to_owned()
}

/// The byte range of each `pub trait` body of the masked `code`.
fn public_trait_bodies(code: &str) -> Vec<std::ops::Range<usize>> {
    code.match_indices("trait ")
        .filter(|(index, _)| {
            let before = code[..*index].trim_end();
            before.ends_with("pub") || before.ends_with("pub unsafe")
        })
        .filter_map(|(index, _)| {
            let open = index + code[index..].find('{')?;
            Some(open..matching_brace(code, open)?)
        })
        .collect()
}

/// Whether the masked struct declaration at line `index` is `pub struct XError` with a public field of owned text.
fn is_text_error_struct(lines: &[&str], index: usize) -> bool {
    let line = lines[index].trim_start();
    let Some(declaration) = line.strip_prefix("pub struct ") else { return false };
    let name: String = declaration.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    if !name.ends_with("Error") {
        return false;
    }
    let rest = declaration[name.len()..].trim_start();
    if let Some(fields) = rest.strip_prefix('(') {
        let fields = fields.split(')').next().unwrap_or_default();
        return fields.split(',').filter_map(|field| field.trim().strip_prefix("pub ")).any(is_owned_text);
    }
    let Some(inline) = rest.strip_prefix('{') else { return false };
    let fields: Vec<&str> = match inline.split_once('}') {
        Some((fields, _)) => fields.split(',').collect(),
        None => lines[index + 1..].iter().map(|line| line.trim()).take_while(|line| *line != "}").collect(),
    };
    fields.iter().any(|field| {
        field
            .trim()
            .strip_prefix("pub ")
            .and_then(|field| field.split_once(':'))
            .is_some_and(|(_, ty)| is_owned_text(ty.trim().trim_end_matches(',')))
    })
}

/// The `pub fn` signatures (and the `fn` items of a `pub trait`), `pub type` aliases and `pub struct XError`
/// declarations of `text` that report an error as text or as a `Box<dyn Error>`, as `(line, signature)`.
fn untyped_errors(text: &str) -> Vec<(usize, String)> {
    let code = masked(text);
    let lines: Vec<&str> = code.lines().collect();
    let traits = public_trait_bodies(&code);
    let mut found = vec![];
    let mut offset = 0;
    for (index, raw) in code.split('\n').take(lines.len()).enumerate() {
        let line_offset = offset;
        offset += raw.len() + 1;
        let line = raw.trim_start();
        if is_text_error_struct(&lines, index) {
            found.push((index + 1, line.to_owned()));
            continue;
        }
        let in_trait = traits.iter().any(|body| body.contains(&line_offset));
        let item = if in_trait { Some(line) } else { line.strip_prefix("pub ") };
        let is_fn = item.is_some_and(|item| FUNCTION_STARTS.iter().any(|start| item.starts_with(start)));
        if !is_fn && !line.starts_with("pub type ") {
            continue;
        }
        let signature = signature_from(&lines, index);
        let returned =
            if is_fn { return_type(&signature) } else { signature.split_once('=').map(|(_, alias)| alias.trim()) };
        if returned.is_some_and(is_untyped_error) {
            found.push((index + 1, signature));
        }
    }
    found
}

#[test]
fn the_error_scan_detects_untyped_public_errors() {
    for signature in [
        "pub fn f() -> Result<(), String> {",
        "pub fn f(\n x: i32,\n) -> Result<(), String> {",
        "pub fn f() -> Result<(), Box<dyn Error + Send + Sync>> {",
        "pub type R<T> = Result<T, String>;",
        "pub struct MyError(pub String);",
        "pub fn f() -> Result<(), &'static str> {",
        "pub fn f() -> Result<(), std::string::String> {",
        "pub fn f() -> Result<(), Cow<'_, str>> {",
        "pub fn f() -> Result<(), (usize, String)> {",
        "pub fn f() -> Result<Vec<(u8, u8)>, String> {",
        "pub fn f() -> impl Future<Output = Result<(), Box<dyn Error>>> {",
        "pub async fn f() -> core::result::Result<(), String> {",
        "pub trait T {\n    fn f(&self) -> Result<(), String>;\n}",
        "pub struct MyError {\n    pub code: u8,\n    pub message: String,\n}",
    ] {
        assert!(!untyped_errors(signature).is_empty(), "{signature}");
    }
    for signature in [
        "pub fn f(callback: impl Fn(i32) -> String) -> Option<String> {",
        "pub fn f() -> Result<(), MyError> {",
        "pub fn f() -> Result<String, MyError> {",
        "pub fn f() -> io::Result<String> {",
        "pub fn f() -> Result<(), (usize, MyError)> {",
        "trait T {\n    fn f(&self) -> Result<(), String>;\n}",
        "pub struct MyError {\n    pub code: u8,\n    message: String,\n}",
        "pub struct MyError {\n    pub field: &'static str,\n}",
        "pub fn f() { let _ = \"-> Result<(), String>\"; }\n// pub fn g() -> Result<(), String> {",
    ] {
        assert!(untyped_errors(signature).is_empty(), "{signature}");
    }
}

#[test]
fn library_errors_are_typed() {
    let mut failures = vec![];
    for (name, (manifest, _)) in &manifests() {
        if NOT_LIBRARIES.contains(&name.as_str()) {
            continue;
        }
        let source = format!("{}/src/", relative(manifest.parent().expect("a manifest has a directory")));
        for (path, text) in sources().iter().filter(|(path, _)| path.starts_with(&source)) {
            failures.extend(untyped_errors(text).iter().map(|(line, signature)| format!("{path}:{line}: `{signature}` reports its error as a String or a Box<dyn Error>; return a typed error enum with a hand-written Display and Error")));
        }
    }
    fail_on(failures);
}
