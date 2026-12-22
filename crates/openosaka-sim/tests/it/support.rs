//! Helpers the test modules share: the synthetic content store (tier 1, built in code) and the imported content (tier
//! 2, the directory named by `OPENOSAKA_CONTENT`).
pub(crate) mod tv_overlay;

/// The VM of the built-in rules, loaded once per thread and kept: a world's VM is not `Sync`, and a test needs one that
/// lives as long as the actor that reads it.
pub(crate) fn rules() -> &'static openosaka_sim::declared::Rules {
    thread_local! {
        static RULES: &'static openosaka_sim::declared::Rules = Box::leak(Box::new(
            openosaka_rules::Ruleset::builtin().rules().expect("the built-in rules load"),
        ));
    }
    RULES.with(|rules| *rules)
}

/// The tables of the built-in rules, built for one test: the rows borrow the built-in ruleset, so they outlive the test.
pub(crate) fn tables() -> openosaka_sim::Tables<'static> {
    openosaka_sim::Tables::of(openosaka_rules::Ruleset::builtin())
}

/// The scene's catalogs of the built-in rules, built for one test.
pub(crate) fn scene_catalog() -> openosaka_scene::Catalog<'static> {
    openosaka_scene::Catalog::of(openosaka_rules::Ruleset::builtin())
}

/// The imported content. Only the tier-2 suites (`content/`, `fidelity/`) use it.
pub(crate) mod imported {
    use std::sync::LazyLock;

    use openosaka_content::{ContentStore, ModelAsset};

    /// The imported content, opened once.
    pub(crate) fn store() -> &'static ContentStore {
        static STORE: LazyLock<ContentStore> =
            LazyLock::new(|| ContentStore::open(&openosaka_testkit::content()).expect("open base content"));
        &STORE
    }

    /// Loads the named imported model, reporting its name if loading fails.
    pub(crate) fn model(name: &str) -> ModelAsset {
        store().load_model(name).unwrap_or_else(|error| panic!("model {name}: {error}"))
    }

    /// The OSAKA model, loaded once.
    pub(crate) fn osaka() -> &'static ModelAsset {
        static OSAKA: LazyLock<ModelAsset> = LazyLock::new(|| model("OSAKA"));
        &OSAKA
    }
}

/// A content store assembled in code: one single-track clip for every animation group the action registry (and the TV
/// shop and the ending roll) loads, and the OSAKA model as a two-transform skeleton. The clips animate nothing
/// visible, so tests on it assert what does not depend on the original's data: action keys, the random stream, money,
/// the clock, the needs, the shop and the ending events.
pub(crate) mod synthetic {
    use std::collections::BTreeSet;
    use std::ops::Deref;

    use openosaka_content::{ContentStore, ModelAsset, SceneNode, TransformNode};
    use openosaka_testkit::Scratch;
    use serde_json::json;

    /// Clip groups the TV shop and the ending roll load besides the registry's own.
    fn extra_groups() -> [&'static str; 4] {
        let tables = openosaka_rules::Ruleset::builtin().tables();
        let (shop, ending) = (tables.shop(), tables.ending());
        [&shop.normal_clip, &shop.ending_clip, &shop.animate_clip, &ending.roll_group].map(String::as_str)
    }
    /// Period, in animation frames, of every synthetic clip.
    const PERIOD: f32 = 60.0;
    /// glTF component type of 32-bit floats.
    const FLOAT: u32 = 5126;

    /// A synthetic content store; its directory lives as long as the store.
    pub(crate) struct Store {
        store: ContentStore,
        _dir: Scratch,
    }

    impl Deref for Store {
        type Target = ContentStore;

        fn deref(&self) -> &ContentStore {
            &self.store
        }
    }
    impl Store {
        pub(crate) fn replace_clip(&self, group: &str, period: f32, durations: &[f32]) {
            let path = self._dir.join(format!("base/anims/{group}.glb"));
            std::fs::write(path, clip_with_durations(group, period, durations)).unwrap();
        }
    }

    /// A GLB container of `json` and `bin`.
    fn glb(json: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
        let mut json_bytes = serde_json::to_vec(json).unwrap();
        json_bytes.resize(json_bytes.len().next_multiple_of(4), b' ');
        let mut bin = bin.to_vec();
        bin.resize(bin.len().next_multiple_of(4), 0);
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut out = b"glTF".to_vec();
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
        out
    }

    /// The clip group `group`: one track moving `osakaRoot` along X through one segment of [`PERIOD`].
    fn clip_glb(group: &str) -> Vec<u8> {
        clip_with_durations(group, PERIOD, &[PERIOD])
    }

    fn clip_with_durations(group: &str, period: f32, durations: &[f32]) -> Vec<u8> {
        let mut segment = Vec::new();
        for duration in durations {
            for value in [*duration, 0.0, 0.0] {
                segment.extend_from_slice(&f32::to_le_bytes(value));
            }
        }
        let json = json!({
            "asset": { "version": "2.0" },
            "buffers": [{ "byteLength": segment.len() }],
            "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": segment.len() }],
            "accessors": [{ "bufferView": 0, "componentType": FLOAT, "count": durations.len(), "type": "VEC3" }],
            "extensions": { "OPENOSAKA_scalar_tracks": {
                "group": group,
                "period": period,
                "tracks": [{
                    "target": { "node": "osakaRoot" }, "target_type": 4, "component": 0,
                    "curve": "x", "mode": 0, "segments": 0,
                }],
            } },
        });
        glb(&json, &segment)
    }

    /// The OSAKA model the registry needs: the actor root and the pelvis.
    pub(crate) fn osaka_model() -> ModelAsset {
        let transform = |name: &str| TransformNode {
            name: name.to_owned(),
            attribute: 1,
            scalars: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            bind_tail: None,
        };
        ModelAsset {
            name: "OSAKA".to_owned(),
            nodes: Vec::<SceneNode>::new(),
            transforms: vec![transform("osakaRoot"), transform("koshi")],
            materials: Vec::new(),
            geometries: Vec::new(),
            meshes: Vec::new(),
            roots: Vec::new(),
            textures: Vec::new(),
            physics: Default::default(),
            lights: Vec::new(),
        }
    }

    /// The base layer of a content directory holding the clip groups in `groups`, opened.
    /// The placeholder digests satisfy manifest syntax; this store does not verify file hashes on load.
    pub(crate) fn store(groups: &BTreeSet<&str>) -> Store {
        let dir = Scratch::new("sim-synthetic");
        std::fs::create_dir_all(dir.join("base/anims")).unwrap();
        let mut manifest = String::from("format = 1\nimporter = \"synthetic\"\nsource = []\ncursors = []\n");
        for group in groups {
            std::fs::write(dir.join(format!("base/anims/{group}.glb")), clip_glb(group)).unwrap();
            manifest.push_str(&format!(
                "\n[[resources]]\nlogical = \"anims/{group}\"\nfile = \"anims/{group}.glb\"\nblake3 = \"{}\"\n",
                "0".repeat(64)
            ));
        }
        std::fs::write(dir.join("base/content.toml"), manifest).unwrap();
        let store = ContentStore::open(dir.as_ref()).unwrap();
        Store { store, _dir: dir }
    }

    /// Every clip group a world loads (the pose-free `wait`, `fade` and callback entries have none).
    pub(crate) fn all_groups() -> BTreeSet<&'static str> {
        let tables = super::tables();
        tables
            .base_entries()
            .iter()
            .map(|entry| entry.group)
            .filter(|group| !group.is_empty())
            .chain(extra_groups())
            .collect()
    }

    /// The store of [`all_groups`].
    pub(crate) fn world_store() -> Store {
        store(&all_groups())
    }
}

/// Shared inputs for ending overlay tests.
pub(crate) mod ending {
    use openosaka_content::ContentStore;
    use openosaka_scene::Catalog;
    use openosaka_scene::overlay::shop::ShopClips;
    use openosaka_scene::scene::CameraProjection;

    pub(crate) const PROJECTION: CameraProjection = CameraProjection {
        fov_factor: openosaka_scene::scene::FOV_FACTOR,
        aspect: 4.0 / 3.0,
        near: openosaka_scene::scene::NEAR_PLANE,
        far: openosaka_scene::scene::FAR_PLANE,
    };

    pub(crate) fn ending_source() -> &'static ContentStore {
        super::imported::store()
    }

    pub(crate) fn ending_clips<'r>(store: &ContentStore, catalog: &Catalog<'r>) -> ShopClips<'r> {
        ShopClips::load(store, catalog).unwrap()
    }
}
