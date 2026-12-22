//! Which of the models mods add are drawn: the accessories the actor wears and the decorations their conditions show.

use super::AutonomousScene;
use crate::SceneError;

impl AutonomousScene<'_> {
    /// Shows the bound accessories the actor wears; `worn` answers for an accessory key.
    pub fn set_bound_accessories(&mut self, worn: impl Fn(&str) -> bool) -> Result<(), SceneError> {
        for &(key, node) in &self.bound_accessories {
            self.pose.set_render_gate(node, if worn(key) { 1.0 } else { 0.0 })?;
        }
        Ok(())
    }

    /// Shows the room decorations `shown` answers for, by their ids, and hides the others.
    pub fn set_decorations_shown(&mut self, shown: impl Fn(&str) -> bool) -> Result<(), SceneError> {
        for &(id, node) in &self.decor_roots {
            self.pose.set_render_gate(node, if shown(id) { 1.0 } else { 0.0 })?;
        }
        Ok(())
    }
}
