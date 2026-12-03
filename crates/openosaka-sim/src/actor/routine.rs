//! Mutable pose and attachment state captured when a visit ends.

use super::ChainPose;
use crate::simulation::{
    RoutineError,
    routine::{Reader, Writer},
};

/// Validates parent chains without revisiting a completed chain for each node.
fn acyclic(parents: &[Option<usize>]) -> bool {
    let mut state = vec![0u8; parents.len()];
    let mut path = Vec::new();
    for start in 0..parents.len() {
        let mut node = Some(start);
        while let Some(index) = node {
            match state[index] {
                0 => {
                    state[index] = 1;
                    path.push(index);
                    node = parents[index];
                }
                1 => return false,
                _ => break,
            }
        }
        for index in path.drain(..) {
            state[index] = 2;
        }
    }
    true
}

impl ChainPose<'_> {
    pub(crate) fn write_routine(&self, writer: &mut Writer) -> Result<(), RoutineError> {
        writer.len(self.transforms.len())?;
        for (transform, blend) in self.transforms.iter().zip(&self.blend) {
            writer.text(transform.name)?;
            writer.u32(transform.kind);
            for value in transform.scalars {
                writer.f32(value);
            }
            writer.f32(transform.render_gate);
            writer.bool(transform.texture_selector.is_some());
            if let Some(value) = transform.texture_selector {
                writer.f32(value);
            }
            for value in blend.weights {
                writer.f32(value);
            }
            for value in blend.queued {
                writer.bool(value);
            }
        }
        writer.len(self.held_texture_selector.len())?;
        for held in &self.held_texture_selector {
            writer.text(held.target)?;
            writer.bool(held.value.is_some());
            if let Some(value) = held.value {
                writer.f32(value);
            }
        }
        writer.len(self.roots.len())?;
        for &root in &self.roots {
            writer.len(root)?;
        }
        for children in &self.children {
            writer.len(children.len())?;
            for &child in children {
                writer.len(child)?;
            }
        }
        Ok(())
    }

    pub(crate) fn read_routine(&mut self, reader: &mut Reader<'_>) -> Result<(), RoutineError> {
        // Reject corrupt magnitudes before they reach angle-folding loops or matrix arithmetic.
        let read_value = |reader: &mut Reader<'_>| {
            let value = reader.f32()?;
            if value.is_finite() && value.abs() <= 10_000.0 { Ok(value) } else { Err(RoutineError::Invalid) }
        };
        let count = self.transforms.len();
        if reader.len(count)? != count {
            return Err(RoutineError::Invalid);
        }
        for (transform, blend) in self.transforms.iter_mut().zip(&mut self.blend) {
            if reader.text(4096)? != transform.name || reader.u32()? != transform.kind {
                return Err(RoutineError::Invalid);
            }
            for value in &mut transform.scalars {
                *value = read_value(reader)?;
            }
            transform.render_gate = read_value(reader)?;
            transform.texture_selector = if reader.bool()? { Some(read_value(reader)?) } else { None };
            for value in &mut blend.weights {
                *value = read_value(reader)?;
            }
            for value in &mut blend.queued {
                *value = reader.bool()?;
            }
        }
        if reader.len(self.held_texture_selector.len())? != self.held_texture_selector.len() {
            return Err(RoutineError::Invalid);
        }
        for held in &mut self.held_texture_selector {
            if reader.text(4096)? != held.target {
                return Err(RoutineError::Invalid);
            }
            held.value = if reader.bool()? { Some(read_value(reader)?) } else { None };
        }
        let root_count = reader.len(count)?;
        let mut roots = Vec::with_capacity(root_count);
        let mut seen = vec![false; count];
        let mut present = vec![false; count];
        for &root in &self.roots {
            present[root] = true;
        }
        for list in &self.children {
            for &child in list {
                present[child] = true;
            }
        }
        for _ in 0..root_count {
            let index = reader.len(count.saturating_sub(1))?;
            if seen[index] {
                return Err(RoutineError::Invalid);
            }
            seen[index] = true;
            roots.push(index);
        }
        let mut children = vec![Vec::new(); count];
        let mut parents = vec![None; count];
        for (parent, list) in children.iter_mut().enumerate() {
            let len = reader.len(count)?;
            for _ in 0..len {
                let child = reader.len(count.saturating_sub(1))?;
                if seen[child] {
                    return Err(RoutineError::Invalid);
                }
                seen[child] = true;
                parents[child] = Some(parent);
                list.push(child);
            }
        }
        if seen != present {
            return Err(RoutineError::Invalid);
        }
        if !acyclic(&parents) {
            return Err(RoutineError::Invalid);
        }
        let osaka_roots = roots.iter().take_while(|&&root| root < self.osaka_len).count();
        if roots[osaka_roots..].iter().any(|&root| root < self.osaka_len) {
            return Err(RoutineError::Invalid);
        }
        self.reparented.clear();
        for (parent, list) in children.iter().enumerate() {
            for &child in list {
                if self.parents[child] != Some(parent) || self.children[parent] != *list {
                    self.reparented.push((parent, child));
                }
            }
        }
        self.children = children;
        self.parents = parents;
        self.osaka_roots = osaka_roots;
        self.roots = roots;
        self.written.fill(true);
        self.gate_written.fill(true);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_chains_accept_shared_ancestors_and_reject_cycles() {
        assert!(acyclic(&[None, Some(0), Some(0), Some(1)]));
        assert!(!acyclic(&[Some(1), Some(2), Some(0)]));
        assert!(!acyclic(&[None, Some(1)]));
        let mut chain: Vec<_> = (0usize..10_000).map(|node| node.checked_sub(1)).collect();
        assert!(acyclic(&chain));
        chain[0] = Some(chain.len() - 1);
        assert!(!acyclic(&chain));
    }
}
