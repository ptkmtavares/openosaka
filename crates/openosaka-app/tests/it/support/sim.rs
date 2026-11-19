//! What the simulation tests share: the imported content store and the progression the original's distributed save
//! carries, built in code.
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use openosaka_content::save::{ItemKey, ProgressView, SavedItem};
use openosaka_content::{ContentStore, ModelAsset};
use openosaka_sim::items::RECEIVERS;

/// The imported content directory (tier 2), read once.
pub(crate) fn base_content() -> &'static Path {
    static CONTENT: LazyLock<PathBuf> = LazyLock::new(openosaka_testkit::content);
    &CONTENT
}

pub(crate) fn store() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> =
        LazyLock::new(|| ContentStore::open(base_content()).expect("open base content"));
    &STORE
}

pub(crate) fn model(name: &str) -> ModelAsset {
    store().load_model(name).unwrap_or_else(|error| panic!("model {name}: {error}"))
}

/// The OSAKA model, loaded once.
pub(crate) fn osaka() -> &'static ModelAsset {
    static OSAKA: LazyLock<ModelAsset> = LazyLock::new(|| model("OSAKA"));
    &OSAKA
}

/// The camera the distributed save commits: the stock words every fresh profile starts from.
pub(crate) const CAMERA_WORDS: [u32; 4] = [0x44d6_fb8d, 0x419a_c724, 0x4234_74b1, 0x4202_e474];

/// The balance of the distributed save.
pub(crate) const BALANCE: u32 = 7940;

/// The receivers the distributed save owns at the start; the other 66 are unowned.
const DISTRIBUTED: [&str; 19] = [
    "alianCap",
    "antenaCap",
    "aoringoCap",
    "chair",
    "clothDefault",
    "clothPink",
    "clothTrainingA",
    "conga",
    "domohornWinkle",
    "door",
    "iceCream",
    "kotatsu",
    "kumaMimi",
    "milk",
    "nenekoCap",
    "nurseCap",
    "pajamaOrange",
    "swimNoSholder2",
    "tv",
];

/// The progression a run starts from: every receiver with a status, the stock camera and the distributed balance.
pub(crate) struct Progression {
    items: Vec<SavedItem<'static>>,
}

impl Progression {
    fn of(owned: impl Fn(&str) -> bool) -> Self {
        let items = RECEIVERS
            .iter()
            .map(|&(key, _, _)| SavedItem { key: ItemKey::Ansi(key.as_bytes()), status: u32::from(owned(key)) })
            .collect();
        Self { items }
    }

    /// The original's distributed save: 19 receivers owned, `ending` among the unowned.
    pub(crate) fn distributed() -> Self {
        Self::of(|key| DISTRIBUTED.contains(&key))
    }

    /// Every receiver owned except `ending` and `unowned`: the save the ending runs start from.
    pub(crate) fn controlled(unowned: &[&str]) -> Self {
        Self::of(|key| key != "ending" && !unowned.contains(&key))
    }

    /// The same progression with `key`'s status changed.
    pub(crate) fn with_status(mut self, key: &str, status: u32) -> Self {
        let item = self.items.iter_mut().find(|item| item.key == ItemKey::Ansi(key.as_bytes()));
        item.unwrap_or_else(|| panic!("no receiver {key}")).status = status;
        self
    }

    /// The same progression plus an item no receiver knows (one a removed mod left behind).
    pub(crate) fn with_unknown(mut self, key: &'static [u8], status: u32) -> Self {
        self.items.push(SavedItem { key: ItemKey::Ansi(key), status });
        self
    }

    pub(crate) fn items(&self) -> &[SavedItem<'static>] {
        &self.items
    }

    pub(crate) fn view(&self) -> ProgressView<'_> {
        ProgressView { camera_words: CAMERA_WORDS, balance: BALANCE, items: &self.items }
    }

    /// Whether the progression owns `key` (the last entry of the key decides, as the loader's does).
    pub(crate) fn owns(&self, key: &str) -> bool {
        self.items
            .iter()
            .rev()
            .find(|item| item.key == ItemKey::Ansi(key.as_bytes()))
            .is_some_and(|item| item.status == 1)
    }
}
