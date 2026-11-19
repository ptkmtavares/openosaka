//! Typed errors in the `pub` signatures of every library.

use std::fs;

use crate::support::{fail_on, manifests, relative, root, rust_files};

/// The crates whose `pub` signatures may report `String` or boxed errors: the binaries report to a person, and this
/// crate has no library code. Every other crate is a library and returns typed errors.
const NOT_LIBRARIES: &[&str] = &["openosaka-app", "openosaka-tidy", "openosaka-wallpaper"];

/// The library files whose `pub fn` still return `String` or boxed errors, each with the phase that removes the entry. Nothing
/// may be added: a new error is a typed enum. Empty since the audits return `AuditError`.
const STRING_ERRORS: &[(&str, &str)] = &[];

/// The return type of the `fn` signature `signature` (`pub fn name<..>(..) -> Ret`), or `None` when it returns `()`.
/// The parameter list is the first parenthesis group outside the generics.
fn return_type(signature: &str) -> Option<&str> {
    let bytes = signature.as_bytes();
    let (mut angle, mut paren) = (0_usize, 0_usize);
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'<' => angle += 1,
            b'>' if index > 0 && bytes[index - 1] != b'-' => angle = angle.saturating_sub(1),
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

/// Whether a returned type reports its error as text or as a trait object.
fn is_untyped_error(returned: &str) -> bool {
    returned.contains("Box<dyn Error")
        || returned.contains("Box<dyn std::error::Error")
        || returned.contains("Box<dyn core::error::Error")
        || (returned.contains("Result<") && returned.ends_with(", String>"))
}

/// The `pub fn` signatures, `pub type` aliases and `pub struct XError(pub String)` newtypes of `text` that report an
/// error as a `String` or a `Box<dyn Error>`, as `(line, signature)`.
fn untyped_errors(text: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = vec![];
    for (index, line) in lines.iter().enumerate() {
        let line = line.trim_start();
        if line.starts_with("pub struct ") && line.contains("Error(pub String)") {
            found.push((index + 1, line.to_owned()));
            continue;
        }
        let is_fn =
            ["pub fn ", "pub const fn ", "pub unsafe fn ", "pub async fn "].iter().any(|start| line.starts_with(start));
        if !is_fn && !line.starts_with("pub type ") {
            continue;
        }
        // The signature ends at its body or its semicolon.
        let mut signature = String::new();
        for part in &lines[index..] {
            signature.push_str(part.trim());
            signature.push(' ');
            if part.contains('{') || part.trim_end().ends_with(';') {
                break;
            }
        }
        let signature = signature.split(['{', ';']).next().unwrap_or_default().trim();
        let returned =
            if is_fn { return_type(signature) } else { signature.split_once('=').map(|(_, alias)| alias.trim()) };
        if returned.is_some_and(is_untyped_error) {
            found.push((index + 1, signature.to_owned()));
        }
    }
    found
}

#[test]
fn library_errors_are_typed() {
    let mut failures = vec![];
    for (name, (manifest, _)) in &manifests() {
        if NOT_LIBRARIES.contains(&name.as_str()) {
            continue;
        }
        let mut files = vec![];
        rust_files(&manifest.parent().expect("a manifest has a directory").join("src"), &mut files);
        for file in files {
            let path = relative(&file);
            let found = untyped_errors(&fs::read_to_string(&file).expect("source file is readable"));
            let listed = STRING_ERRORS.iter().any(|(entry, _)| *entry == path);
            if found.is_empty() && listed {
                failures.push(format!("{path}: listed in STRING_ERRORS but no longer returns a String or a boxed error; remove it from STRING_ERRORS"));
            } else if !listed {
                failures.extend(found.iter().map(|(line, signature)| format!("{path}:{line}: `{signature}` reports its error as a String or a Box<dyn Error>; return a typed error enum with a hand-written Display and Error (skill openosaka-code), or list the file in STRING_ERRORS with the phase that removes it")));
            }
        }
    }
    for (path, _) in STRING_ERRORS {
        if !root().join(path).is_file() {
            failures.push(format!("{path}: listed in STRING_ERRORS but missing; remove it from STRING_ERRORS"));
        }
    }
    fail_on(failures);
}
