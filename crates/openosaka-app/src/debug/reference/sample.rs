use std::path::PathBuf;

const ORIGINAL_WIDTH: u32 = 640;
const ORIGINAL_HEIGHT: u32 = 480;
/// Size of the 800x600 reference captures (`queue-v34-reference-800`, `queue-v35-reference`).
const REFERENCE_SIZE: (u32, u32) = (800, 600);

#[derive(Clone, Copy)]
pub(crate) enum Sample {
    QueueV34,
    QueueV34Reference800,
    QueueV35Reference,
}

impl Sample {
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "queue-v34" => Ok(Self::QueueV34),
            "queue-v34-reference-800" => Ok(Self::QueueV34Reference800),
            "queue-v35-reference" => Ok(Self::QueueV35Reference),
            _ => Err(format!(
                "unsupported --sample {value:?}; full ordered render profiles are queue-v34, queue-v34-reference-800, and queue-v35-reference (v32/v33 are CPU regression fixtures only)"
            )),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::QueueV34 => "queue-v34",
            Self::QueueV34Reference800 => "queue-v34-reference-800",
            Self::QueueV35Reference => "queue-v35-reference",
        }
    }

    /// Fixture directory relative to `$OPENOSAKA_RUNTIME`.
    pub(super) fn fixture_subdir(self) -> &'static str {
        match self {
            Self::QueueV34 | Self::QueueV34Reference800 => "source-fixtures/queue-v34",
            Self::QueueV35Reference => "source-fixtures/queue-v35",
        }
    }

    /// The fixture directory under the local runtime fixture tree named by `OPENOSAKA_RUNTIME`.
    pub(super) fn fixture_path(self) -> Result<PathBuf, String> {
        let runtime = std::env::var_os("OPENOSAKA_RUNTIME")
            .ok_or("OPENOSAKA_RUNTIME is not set: point it at the local runtime fixture directory")?;
        Ok(PathBuf::from(runtime).join(self.fixture_subdir()))
    }

    pub(super) fn source_extent(self) -> (u32, u32) {
        match self {
            Self::QueueV34 | Self::QueueV34Reference800 => (ORIGINAL_WIDTH, ORIGINAL_HEIGHT),
            Self::QueueV35Reference => REFERENCE_SIZE,
        }
    }

    pub(super) fn extent(self) -> (u32, u32) {
        match self {
            Self::QueueV34 => (ORIGINAL_WIDTH, ORIGINAL_HEIGHT),
            Self::QueueV34Reference800 | Self::QueueV35Reference => REFERENCE_SIZE,
        }
    }

    pub(super) fn render_phases(self) -> &'static [&'static str] {
        match self {
            Self::QueueV34 => &["marker", "reference"],
            Self::QueueV34Reference800 | Self::QueueV35Reference => &["reference"],
        }
    }

    pub(super) fn prepare_before_loop(self) -> &'static [&'static str] {
        match self {
            Self::QueueV34 => &["marker"],
            Self::QueueV34Reference800 => &["marker", "reference"],
            Self::QueueV35Reference => &["reference"],
        }
    }

    pub(super) fn classification(self) -> &'static str {
        match self {
            Self::QueueV34 => {
                "same-launch source-only marker/reference profile at 640x480; marker is first-pose chronology, reference is the unmodified comparison candidate"
            }
            Self::QueueV34Reference800 => {
                "native viewport exercise from the 640x480 queue-v34 case; no same-launch 800x600 original pixel reference"
            }
            Self::QueueV35Reference => {
                "same-case front-facing original 800x600 reference capture from queue-v35; unmodified comparison candidate, pixel parity pending renderer proof"
            }
        }
    }

    pub(super) fn marker_phase_role(self) -> &'static str {
        match self {
            Self::QueueV34 => {
                "unperturbed source ambient/material extra; original marker c80.xyz debugger discriminator is not reproduced, and its marker PNG is not a native-source pixel target; exact probe_perturbation is in source fixture metadata"
            }
            Self::QueueV34Reference800 => {
                "not presented by this viewport-only profile; original marker c80.xyz debugger discriminator is not reproduced"
            }
            Self::QueueV35Reference => {
                "source marker phase is replayed internally for chronology but not presented by this reference-only profile; no marker pixel comparison is produced"
            }
        }
    }

    pub(super) fn reference_phase_role(self) -> &'static str {
        match self {
            Self::QueueV34 => {
                "unmodified source frame; eligible for original pixel comparison only at matched 640x480; native pixel parity remains pending"
            }
            Self::QueueV34Reference800 => {
                "unmodified left-facing 640x480 queue-v34 source scene; 800x600 is a viewport exercise, not a comparison to the front-facing queue-v35 original, and has no same-case 800x600 reference"
            }
            Self::QueueV35Reference => {
                "unmodified front-facing original 800x600 same-case frame; comparison candidate, but pixel parity is unproven pending parent renderer proof"
            }
        }
    }
}
