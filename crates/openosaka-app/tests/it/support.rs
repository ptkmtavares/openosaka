//! What the tests of the `openosaka` binary share: an isolated environment to run it in.
#[cfg(feature = "debug")]
pub(crate) mod mcp;
pub(crate) mod play;
pub(crate) mod sim;
pub(crate) mod sound;

use std::{
    io,
    ops::Deref,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// A testkit scratch directory whose `home`, `config` and `state` directories replace the user's (`APPDATA` and
/// `LOCALAPPDATA` on Windows), so no real settings file, profile or session is read or created.
pub(crate) struct Scratch(openosaka_testkit::Scratch);

impl Scratch {
    pub(crate) fn new(name: &str) -> io::Result<Self> {
        Self::with_home(openosaka_testkit::Scratch::new(name))
    }

    /// For a test that locks a profile in its own process while it spawns the binary.
    pub(crate) fn exclusive(name: &str) -> io::Result<Self> {
        Self::with_home(openosaka_testkit::Scratch::exclusive(name))
    }

    fn with_home(scratch: openosaka_testkit::Scratch) -> io::Result<Self> {
        std::fs::create_dir_all(scratch.join("home"))?;
        Ok(Self(scratch))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// The default settings file of the isolated environment.
    pub(crate) fn settings(&self) -> PathBuf {
        let app = if cfg!(windows) { "OpenOsaka" } else { "openosaka" };
        self.path().join("config").join(app).join("settings.toml")
    }

    /// The state directory of the isolated environment: where the game keeps its saves and its session journals.
    pub(crate) fn state(&self) -> PathBuf {
        let app = if cfg!(windows) { "OpenOsaka" } else { "openosaka" };
        self.path().join("state").join(app)
    }

    /// A content directory with a manifest and nothing else: enough for `doctor`'s content check and for `play` to
    /// accept `--content`.
    pub(crate) fn empty_content(&self) -> io::Result<PathBuf> {
        let content = self.path().join("content");
        std::fs::create_dir_all(content.join("base"))?;
        std::fs::write(
            content.join("base/content.toml"),
            "format = 2\nimporter = \"test\"\nsource = []\ncursors = []\n",
        )?;
        Ok(content)
    }

    /// `openosaka` in the isolated environment, with the variables that would change its behavior removed.
    pub(crate) fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_openosaka"));
        command
            .env("HOME", self.path().join("home"))
            .env("XDG_CONFIG_HOME", self.path().join("config"))
            .env("XDG_STATE_HOME", self.path().join("state"))
            .env("APPDATA", self.path().join("config"))
            .env("LOCALAPPDATA", self.path().join("state"))
            .env_remove("VISUAL")
            .env_remove("EDITOR")
            .env_remove("OPENOSAKA_ORIGINAL");
        command
    }

    /// `openosaka args..` in the isolated environment.
    pub(crate) fn run(&self, args: &[&str]) -> io::Result<Output> {
        self.command().args(args).output()
    }
}

impl Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        self.path()
    }
}

pub(crate) fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Whether a source of a `debug power` report has a figure or says why it has none (never fails, never omitted).
#[cfg(feature = "debug")]
pub(crate) fn answered(source: &serde_json::Value) -> bool {
    ["watts", "cpu_percent"].iter().any(|figure| source[figure].is_number())
        || ["unavailable", "not_applicable"].iter().any(|reason| source[reason].is_string())
}
