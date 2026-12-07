//! The layers of gameplay a world plays with.
//!
//! The [`Layer::Original`] rules are the original game's: frozen, and the only ones the `original` preset plays. The
//! [`Layer::OpenOsaka`] rules are what OpenOsaka adds on top, such as the content the original stores and never
//! reaches. A rule that belongs to a layer other than the original's says so (`layer = "openosaka"` in the rules,
//! `a.layer("openosaka")` in a script) instead of reading a flag.

/// A layer of rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// What the original game does. Always played.
    Original,
    /// What OpenOsaka adds on top of the original; `game.hidden_content` plays it.
    OpenOsaka,
}

impl Layer {
    /// The layer the rules call `name` (`original` or `openosaka`).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "original" => Some(Self::Original),
            "openosaka" => Some(Self::OpenOsaka),
            _ => None,
        }
    }
}

/// The layers a world plays with: the original's, and optionally OpenOsaka's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layers {
    openosaka: bool,
}

impl Layers {
    /// Only the original's rules: what the `original` preset plays.
    pub const ORIGINAL: Self = Self { openosaka: false };
    /// The original's rules and OpenOsaka's.
    pub const ALL: Self = Self { openosaka: true };

    /// The original's rules, plus OpenOsaka's when `openosaka` is set.
    pub const fn with_openosaka(openosaka: bool) -> Self {
        Self { openosaka }
    }

    /// Whether `layer` is played.
    pub const fn includes(self, layer: Layer) -> bool {
        match layer {
            Layer::Original => true,
            Layer::OpenOsaka => self.openosaka,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_original_layer_is_always_played() {
        for layers in [Layers::ORIGINAL, Layers::ALL, Layers::with_openosaka(false), Layers::with_openosaka(true)] {
            assert!(layers.includes(Layer::Original));
        }
        assert!(!Layers::ORIGINAL.includes(Layer::OpenOsaka));
        assert!(Layers::ALL.includes(Layer::OpenOsaka));
        assert_eq!(Layers::with_openosaka(false), Layers::ORIGINAL);
        assert_eq!(Layers::with_openosaka(true), Layers::ALL);
    }
}
