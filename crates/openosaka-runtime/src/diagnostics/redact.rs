//! Best-effort removal of the user's folders from a warning text before it enters a capture. Only the folders that are
//! known are replaced: other personal details in a text stay.

use std::{
    path::Path,
    sync::{LazyLock, Mutex, PoisonError},
};

/// Longest text kept in a capture record; a longer one is cut at a character boundary.
const MAX_TEXT: usize = 2048;

/// Folders registered by the frontends, replaced by their marker.
static ROOTS: LazyLock<Mutex<Vec<(String, &'static str)>>> = LazyLock::new(|| Mutex::new(Vec::new()));

/// Names `path` as `marker` in every text that enters a capture, for example the content folder as `<content>`.
pub fn remember_root(path: &Path, marker: &'static str) {
    let root = path.to_string_lossy().trim_end_matches(['/', '\\']).to_owned();
    if !root.is_empty() {
        ROOTS.lock().unwrap_or_else(PoisonError::into_inner).push((root, marker));
    }
}

/// The folders every user has: the state and settings folders and the home folder, most specific first.
fn defaults() -> Vec<(String, &'static str)> {
    let mut roots = Vec::new();
    let mut add = |path: Option<std::path::PathBuf>, marker| {
        if let Some(path) = path {
            roots.push((path.to_string_lossy().trim_end_matches(['/', '\\']).to_owned(), marker));
        }
    };
    add(openosaka_config::default_state_dir(openosaka_config::host_env, openosaka_config::IS_WINDOWS), "<state>");
    add(
        openosaka_config::default_path(openosaka_config::host_env, openosaka_config::IS_WINDOWS)
            .and_then(|settings| settings.parent().map(Path::to_path_buf)),
        "<config>",
    );
    for variable in ["HOME", "USERPROFILE"] {
        add(openosaka_config::host_env(variable).map(Into::into), "~");
    }
    roots
}

/// `text` with the known folders replaced by their markers, cut to [`MAX_TEXT`].
pub(super) fn redact(text: &str) -> String {
    let mut roots = defaults();
    roots.extend(ROOTS.lock().unwrap_or_else(PoisonError::into_inner).iter().cloned());
    roots.retain(|(root, _)| !root.is_empty() && root != "/");
    roots.sort_by_key(|(root, _)| std::cmp::Reverse(root.len()));
    let mut out = text.to_owned();
    for (root, marker) in &roots {
        out = replace_root(&out, root, marker);
    }
    if out.len() > MAX_TEXT {
        let end = (0..=MAX_TEXT).rev().find(|&index| out.is_char_boundary(index)).unwrap_or(0);
        out.truncate(end);
        out.push_str("...");
    }
    out
}

fn is_separator(c: char) -> bool {
    matches!(c, '/' | '\\')
}

/// How far `root` reaches from the start of `text`: a run of separators in either matches a run of separators in the
/// other, whichever kind they are, and on Windows letters match whatever their case.
fn match_len(text: &str, root: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    let mut wanted_chars = root.chars().peekable();
    let mut end = 0;
    while let Some(wanted) = wanted_chars.next() {
        let (index, found) = chars.next()?;
        let same = (is_separator(wanted) && is_separator(found))
            || wanted == found
            || (cfg!(windows) && wanted.eq_ignore_ascii_case(&found));
        if !same {
            return None;
        }
        end = index + found.len_utf8();
        if is_separator(wanted) {
            while wanted_chars.next_if(|&c| is_separator(c)).is_some() {}
            while let Some((next, extra)) = chars.next_if(|&(_, c)| is_separator(c)) {
                end = next + extra.len_utf8();
            }
        }
    }
    Some(end)
}

/// Replaces `root` where it ends a path component, so `/home/a` does not match inside `/home/ab`.
fn replace_root(text: &str, root: &str, marker: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut last, mut at) = (0, 0);
    while at < text.len() {
        let ends_component = |end: usize| {
            text[end..].chars().next().is_none_or(|next| {
                matches!(next, '"' | '\'' | ':' | ',' | ';' | ')' | ']' | '.')
                    || is_separator(next)
                    || next.is_whitespace()
            })
        };
        if let Some(len) = match_len(&text[at..], root).filter(|len| ends_component(at + len)) {
            out.push_str(&text[last..at]);
            out.push_str(marker);
            at += len;
            last = at;
        } else {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_folders_are_replaced_whole_and_longest_first() {
        remember_root(Path::new("/srv/osaka-test/content/"), "<content>");
        remember_root(Path::new("/srv/osaka-test"), "<test>");
        remember_root(Path::new("\\\\?\\srv\\osaka-verbatim"), "<verbatim>");
        let cases = [
            ("mod `a` in /srv/osaka-test/content/mods/a.zip: bad", "mod `a` in <content>/mods/a.zip: bad"),
            ("cannot read '/srv/osaka-test': denied", "cannot read '<test>': denied"),
            ("/srv/osaka-testing/x is another folder", "/srv/osaka-testing/x is another folder"),
            ("could not open \\srv\\\\osaka-test//content/a.zip", "could not open <content>/a.zip"),
            ("a verbatim \\\\?\\srv\\osaka-verbatim\\x", "a verbatim <verbatim>\\x"),
        ];
        for (text, expected) in cases {
            assert_eq!(redact(text), expected, "{text}");
        }
    }

    #[test]
    fn a_long_text_is_cut_on_a_character_boundary() {
        let cut = redact(&"é".repeat(MAX_TEXT));
        assert!(cut.ends_with("...") && cut.len() <= MAX_TEXT + 3);
    }
}
