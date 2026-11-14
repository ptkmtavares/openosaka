//! The outside directories of tier-2 tests. A missing variable or path fails the test naming the variable: a tier-2
//! test never skips silently and never falls back to a repository path.
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// The directory named by `var`, or why there is none. `hint` says what the directory holds.
fn directory(var: &str, value: Option<OsString>, hint: &str) -> Result<PathBuf, String> {
    let dir = PathBuf::from(value.ok_or_else(|| format!("{var} is not set: point it at {hint}"))?);
    if dir.is_dir() { Ok(dir) } else { Err(format!("{var}={} is not a directory", dir.display())) }
}

/// A directory holding imported content: `<dir>/base/content.toml` exists.
fn imported_content(value: Option<OsString>) -> Result<PathBuf, String> {
    let dir = directory("OPENOSAKA_CONTENT", value, "the imported content directory")?;
    if Path::new(&dir).join("base/content.toml").is_file() {
        Ok(dir)
    } else {
        Err(format!("OPENOSAKA_CONTENT={} holds no imported base content", dir.display()))
    }
}

/// The directory named by `var`, for a local fixture tree that has no reader of its own.
pub fn fixture_root(var: &str) -> PathBuf {
    directory(var, std::env::var_os(var), "the local fixture directory").unwrap_or_else(|message| panic!("{message}"))
}

/// The imported content directory (tier 2): `OPENOSAKA_CONTENT`, which must hold `base/content.toml`.
pub fn content() -> PathBuf {
    imported_content(std::env::var_os("OPENOSAKA_CONTENT")).unwrap_or_else(|message| panic!("{message}"))
}

/// The original game directory (tier 2): `OPENOSAKA_ORIGINAL`. Only the importer's tests read it; read only.
pub fn original() -> PathBuf {
    directory("OPENOSAKA_ORIGINAL", std::env::var_os("OPENOSAKA_ORIGINAL"), "the original game directory")
        .unwrap_or_else(|message| panic!("{message}"))
}

/// The runtime fixture tree (tier 2): `OPENOSAKA_RUNTIME`.
pub fn runtime() -> PathBuf {
    fixture_root("OPENOSAKA_RUNTIME")
}

/// The reverse-evidence tree (tier 2): `OPENOSAKA_REVERSE`.
pub fn reverse() -> PathBuf {
    fixture_root("OPENOSAKA_REVERSE")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_variable_is_named_in_the_failure() {
        let error = directory("OPENOSAKA_RUNTIME", None, "the local fixture directory").unwrap_err();
        assert!(error.starts_with("OPENOSAKA_RUNTIME is not set"), "{error}");
        let error = imported_content(None).unwrap_err();
        assert!(error.starts_with("OPENOSAKA_CONTENT is not set"), "{error}");
    }

    #[test]
    fn a_path_that_is_not_a_directory_is_named_in_the_failure() {
        let missing = std::env::temp_dir().join("openosaka-testkit-no-such-directory");
        let error = directory("OPENOSAKA_REVERSE", Some(missing.clone().into()), "the evidence").unwrap_err();
        assert!(error.contains("OPENOSAKA_REVERSE") && error.contains("not a directory"), "{error}");
    }

    #[test]
    fn content_needs_an_imported_base_layer() {
        let scratch = crate::Scratch::new("fixtures-content");
        let error = imported_content(Some(scratch.as_os_str().to_owned())).unwrap_err();
        assert!(error.contains("OPENOSAKA_CONTENT") && error.contains("no imported base content"), "{error}");
        std::fs::create_dir_all(scratch.join("base")).unwrap();
        std::fs::write(scratch.join("base/content.toml"), "format = 1\n").unwrap();
        assert_eq!(imported_content(Some(scratch.as_os_str().to_owned())).unwrap(), scratch.to_path_buf());
    }
}
