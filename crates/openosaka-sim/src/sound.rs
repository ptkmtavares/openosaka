//! HGA `Sound` property nodes: the 18 cue handles of `FUN_0042d8c0`.
//! A Sound node is an HGM transform whose render gate (component 13,
//! `+0x124`) an HGA control writes. The draw-tree walker reaches it through slot 5 (`00462f80`): a zero
//! gate ends the node's whole visit, a nonzero one fires the cue handle (`00464dc0`) and then visits the
//! children. The visit is level triggered, once per engine-update callback after the update, whatever
//! the pose did before; there is no edge latch.
//!
//! The walked tree is the live one (`ChainPose::children`): the 26 wrapper actions (`00403e90`,
//! `registry::wrappers()`) move a node with `AddChild`, so a carried item's `<item>Handling` hangs under its
//! `<item>Init` at rest and under Osaka's `osakaHandling{L,R,C}` while held (CONFIRMED live).
//! The ancestors the walker passes are therefore whatever the tree says: for a placed
//! item `Handling`, `Init`, `Root`, the item element `<item>_root`; for a held one the hand, the arm/spine bones,
//! `koshi`, `osakaRoot`, `osaka2002` and the actor instance (`roomOut` gate).
use crate::actor::ChainPose;
use crate::audio_event::AudioEvent;
use crate::simulation::Items;

/// `(property base, cue key)` in handle-slot order (`439e6d..43adf2`, slots `+0x164..+0x1a8`).
pub const SOUND_CUES: [(&str, &str); 18] = [
    ("lightSaberSound", "lightSaber"),
    ("teleporterSound0", "teleporterIn"),
    ("teleporterSound1", "teleporterOut"),
    ("congaSound0", "conga0"),
    ("congaSound1", "conga1"),
    ("congaSound2", "conga2"),
    ("congaSound3", "conga3"),
    ("otamaSound", "otama"),
    ("bodyBladeSound", "bodyBlade"),
    ("doorOutSound", "doorOut"),
    ("doorInSound", "doorIn"),
    ("chairSound0", "chair0"),
    ("chairSound1", "chair1"),
    ("furoSound0", "furo0"),
    ("furoSound1", "furo1"),
    ("furoSound2", "furo2"),
    ("furoSound3", "furo3"),
    ("tvBrokenSound", "tvBroken"),
];

/// Children of `renderRootMain` (the instance elements, one per model) in list order, read from the live original's
/// rest tree. The walker visits them in this order, so
/// it is the cross-model order of simultaneous cues. Each element parents its model root (`<item>Root`, the OSAKA
/// model's `osaka2002`).
const ELEMENT_ORDER: [&str; 25] = [
    "room_root",
    "osaka_mdl_root",
    "door_root",
    "chair_root",
    "tv_root",
    "kotatsu_root",
    "bodyBlade_root",
    "domohornWinkle_root",
    "punchingBag_root",
    "bodyVac_root",
    "lightSaber_root",
    "papaMakura_root",
    "segway_root",
    "bodyVibrator_root",
    "teleporter_root",
    "conga_root",
    "houchou_root",
    "otama_root",
    "flypanB_root",
    "reizouko_root",
    "senpuki_root",
    "milk_root",
    "iceCream_root",
    "furin_root",
    "diabolos_root",
];

/// One model root the walker enters, and the gate of the instance element above it.
#[derive(Debug)]
struct Visit {
    root: usize,
    owner: VisitOwner,
}

#[derive(Debug)]
enum VisitOwner {
    Actor,
    Item { receiver: Option<usize> },
}

impl VisitOwner {
    fn is_open(&self, items: &Items<'_>, actor_gate: Option<f32>) -> bool {
        match self {
            Self::Actor => open_gate(actor_gate.unwrap_or(1.0)),
            Self::Item { receiver } => receiver.is_none_or(|index| items.scene_gates[index]),
        }
    }
}

/// Every Sound node of the loaded scene models, by pose index, and the model roots in walker order.
#[derive(Debug, Default)]
pub struct SoundGraph {
    cues: Vec<Option<&'static str>>,
    visits: Vec<Visit>,
}

impl SoundGraph {
    /// Resolves the 18 Sound targets against `pose` and orders its model roots like `renderRootMain`'s children.
    pub fn new(pose: &ChainPose<'_>) -> Self {
        let cues = pose
            .transforms()
            .iter()
            .map(|transform| SOUND_CUES.iter().find(|(base, _)| *base == transform.name()).map(|&(_, cue)| cue))
            .collect();
        let (roots, osaka_roots) = pose.roots();
        let mut visits: Vec<(usize, Visit)> = roots
            .iter()
            .enumerate()
            .map(|(position, &root)| {
                if position < osaka_roots {
                    let rank = ELEMENT_ORDER.iter().position(|&known| known == "osaka_mdl_root").unwrap_or(usize::MAX);
                    (rank, Visit { root, owner: VisitOwner::Actor })
                } else {
                    let name = pose.transforms()[root].name();
                    let key = name.strip_suffix("Root").unwrap_or(name);
                    let receiver = crate::items::receivers()
                        .iter()
                        .position(|&(r_key, class, _)| r_key == key && class == crate::items::ItemKind::RoomItem);
                    let rank = ELEMENT_ORDER
                        .iter()
                        .position(|known| known.strip_suffix("_root") == Some(key))
                        .unwrap_or(usize::MAX);
                    (rank, Visit { root, owner: VisitOwner::Item { receiver } })
                }
            })
            .collect();
        visits.sort_by_key(|(rank, _)| *rank);
        Self { cues, visits: visits.into_iter().map(|(_, visit)| visit).collect() }
    }

    /// Resolves the 18 Sound targets of `model` (OSAKA) plus the scene prop models.
    pub fn from_model(model: &openosaka_content::ModelAsset, props: &[&openosaka_content::ModelAsset]) -> Option<Self> {
        let pose = ChainPose::rest(model)?.with_props(props);
        Some(Self::new(&pose))
    }

    /// Number of resolved Sound nodes.
    pub fn len(&self) -> usize {
        self.cues.iter().flatten().count()
    }

    /// True when no Sound node is resolved.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Appends the cues fired by the walker's visit of this callback to `events`, in visit order: a depth-first walk of
    /// the LIVE tree (`ChainPose::children`, which wrapper re-parents change) from every model root. `actor_gate` is
    /// the actor instance gate written by `roomOut` (`None` until the first write, when the actor is shown): it gates
    /// the OSAKA model, so only paths through it (carried items under the hand) see it. A prop model's root is gated
    /// by its item's scene element (`<item>_root`), so only paths through it (placed items) see that.
    pub fn append_fires(
        &self,
        pose: &ChainPose<'_>,
        items: &Items<'_>,
        actor_gate: Option<f32>,
        events: &mut Vec<AudioEvent>,
    ) {
        for visit in &self.visits {
            if pose.roots().0.contains(&visit.root) && visit.owner.is_open(items, actor_gate) {
                self.visit(pose, visit.root, events);
            }
        }
    }

    /// Slot 5 (`00462f80`): a closed gate ends the node's whole visit; an open one fires the cue handle and then
    /// visits the children in list order.
    fn visit(&self, pose: &ChainPose<'_>, node: usize, events: &mut Vec<AudioEvent>) {
        if !open_gate(pose.transforms()[node].render_gate()) {
            return;
        }
        if let Some(cue) = self.cues[node] {
            events.push(AudioEvent::Cue(cue));
        }
        for &child in pose.children(node) {
            self.visit(pose, child, events);
        }
    }
}

/// `00462f84..00462f95`: `fcomp` against `0.0`, then `test ah,0x40` ends the visit when C3 is set, which is
/// equality and also the unordered (NaN) result.
fn open_gate(gate: f32) -> bool {
    gate != 0.0 && !gate.is_nan()
}
