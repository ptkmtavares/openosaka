//! The transforms the pose holds besides the actor's: those of the scene models that actor groups animate, and the
//! elements of the mods' props.

use super::{ChainPose, TransformBlend, TransformPose};
use openosaka_content::ModelAsset;

impl<'a> ChainPose<'a> {
    /// Adds `model`'s scene tree for the transforms it owns (pose index `>= start`).
    pub(super) fn add_tree(&mut self, model: &'a ModelAsset, start: usize) {
        use openosaka_content::NodeReference;
        self.children.resize(self.transforms.len(), Vec::new());
        let index = |this: &Self, node: usize| match model.nodes[node].reference {
            NodeReference::Transform(_) => this.index_of(&model.nodes[node].name).filter(|&pose| pose >= start),
            NodeReference::Mesh(_) => None,
        };
        for (node, definition) in model.nodes.iter().enumerate() {
            let Some(pose) = index(&*self, node) else { continue };
            self.children[pose] = definition.children.iter().filter_map(|&child| index(&*self, child)).collect();
        }
        let roots: Vec<usize> = model.roots.iter().filter_map(|&root| index(&*self, root)).collect();
        self.roots.extend(roots);
        self.parents.resize(self.transforms.len(), None);
        self.parents.fill(None);
        for (parent_index, list) in self.children.iter().enumerate() {
            for &child in list {
                if child < self.parents.len() && self.parents[child].is_none() {
                    self.parents[child] = Some(parent_index);
                }
            }
        }
    }

    /// Appends the transforms of scene prop models (rest values and attribute gates) that actor groups also
    /// animate, e.g. `conga` in CONGA or `chair` in CHAIR (group controls target transforms by name,
    /// `0045d4c0`). Names already present keep their first owner.
    pub fn with_props(mut self, props: &[&'a ModelAsset]) -> Self {
        for model in props {
            let start = self.transforms.len();
            for source in &model.transforms {
                if self.transforms.iter().any(|transform| transform.name == source.name) {
                    continue;
                }
                self.transforms.push(TransformPose {
                    name: &source.name,
                    scalars: source.scalars,
                    render_gate: source.attribute as i32 as f32,
                    texture_selector: None,
                    kind: if source.bind_tail.is_some() { 11 } else { 4 },
                });
                self.blend.push(TransformBlend::default());
                self.written.push(true);
                self.gate_written.push(false);
            }
            self.add_tree(model, start);
        }
        self
    }

    /// Appends one hidden transform for each scene element of a mod's prop: the render gate that `a.show`, `a.hide`
    /// and clips write, and that the scene reads to draw the prop.
    pub fn with_elements(mut self, elements: impl Iterator<Item = &'a str>) -> Self {
        for name in elements {
            self.transforms.push(TransformPose {
                name,
                scalars: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                render_gate: 0.0,
                texture_selector: None,
                kind: 4,
            });
            self.blend.push(TransformBlend::default());
            self.written.push(true);
            self.gate_written.push(false);
            self.children.push(Vec::new());
            self.parents.push(None);
        }
        self
    }
}
