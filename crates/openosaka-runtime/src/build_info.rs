//! What a binary was built from: version, commit, whether the tree was modified, target, profile and the Cargo
//! features that are on. The commit, target and profile come from this crate's `build.rs`.
use serde::{Deserialize, Serialize};

/// The identity of one build; [`build_info`] fills it for the running binary. It is part of the session journal's
/// header and of `doctor --json`, so it reads back as well as it writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildInfo {
    /// The workspace version (`CARGO_PKG_VERSION`).
    pub version: String,
    /// Short commit hash of the checkout, or `unknown` when it was built without git and `OPENOSAKA_BUILD_COMMIT`.
    pub commit: String,
    /// Whether the working tree had uncommitted changes; `None` when git could not tell.
    pub dirty: Option<bool>,
    /// The target triple.
    pub target: String,
    /// The Cargo profile (`debug` or `release`).
    pub profile: String,
    /// The Cargo features that were on, as the frontend passed and as this crate has them.
    pub features: Vec<String>,
}

impl BuildInfo {
    /// The text after the program name in `--version`: `<version> (commit <c>[, modified], <profile>, <target>)`, then
    /// the feature list on a second line.
    pub fn long_version(&self) -> String {
        let modified = if self.dirty == Some(true) { ", modified" } else { "" };
        format!(
            "{} (commit {}{modified}, {}, {})\nfeatures: {}",
            self.version,
            self.commit,
            self.profile,
            self.target,
            self.features.join(" ")
        )
    }
}

/// The build identity of the running binary. `extra_features` are the frontend's own features (name, on or off); the
/// runtime adds the one it has itself (`audio`).
pub fn build_info(extra_features: &[(&str, bool)]) -> BuildInfo {
    let own = [("audio", cfg!(feature = "audio"))];
    BuildInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        commit: env!("OPENOSAKA_COMMIT").to_owned(),
        dirty: match env!("OPENOSAKA_DIRTY") {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        target: env!("OPENOSAKA_TARGET").to_owned(),
        profile: env!("OPENOSAKA_PROFILE").to_owned(),
        features: extra_features
            .iter()
            .chain(own.iter())
            .filter(|(_, on)| *on)
            .map(|(name, _)| (*name).to_owned())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(dirty: Option<bool>) -> BuildInfo {
        BuildInfo {
            version: "1.2.3".to_owned(),
            commit: "abcdef123456".to_owned(),
            dirty,
            target: "x86_64-test".to_owned(),
            profile: "release".to_owned(),
            features: vec!["window".to_owned(), "audio".to_owned()],
        }
    }

    #[test]
    fn long_version_names_commit_profile_target_and_features() {
        for (dirty, expected) in [
            (Some(true), "1.2.3 (commit abcdef123456, modified, release, x86_64-test)\nfeatures: window audio"),
            (Some(false), "1.2.3 (commit abcdef123456, release, x86_64-test)\nfeatures: window audio"),
            (None, "1.2.3 (commit abcdef123456, release, x86_64-test)\nfeatures: window audio"),
        ] {
            assert_eq!(info(dirty).long_version(), expected, "{dirty:?}");
        }
    }

    #[test]
    fn only_the_features_that_are_on_are_listed() {
        let info = build_info(&[("window", true), ("mods", false)]);
        assert!(info.features.iter().any(|f| f == "window") && !info.features.iter().any(|f| f == "mods"));
    }
}
