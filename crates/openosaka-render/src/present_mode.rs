//! `frame.present_mode`: the mode a caller asks for and how it resolves against what a surface supports.

use openosaka_config::PresentMode;

/// The present mode a caller asks for; the surface reports the mode it actually uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentModeRequest {
    /// Wait for the vertical blank: no tearing. Every surface supports it.
    Fifo,
    /// Like [`PresentModeRequest::Fifo`], but a frame that misses the blank is shown at once and may tear.
    FifoRelaxed,
    /// No tearing; the newest frame replaces the one waiting for the blank (low latency).
    Mailbox,
    /// Present without waiting for the vertical blank: may tear.
    Immediate,
}

impl From<PresentMode> for PresentModeRequest {
    fn from(mode: PresentMode) -> Self {
        match mode {
            PresentMode::Fifo => Self::Fifo,
            PresentMode::FifoRelaxed => Self::FifoRelaxed,
            PresentMode::Mailbox => Self::Mailbox,
            PresentMode::Immediate => Self::Immediate,
        }
    }
}

impl PresentModeRequest {
    /// The modes to try, best first: the requested one, then the nearest below it, down to FIFO, which every surface
    /// supports (immediate, mailbox, fifo; mailbox, fifo; fifo-relaxed, fifo).
    fn preference(self) -> &'static [wgpu::PresentMode] {
        use wgpu::PresentMode::{Fifo, FifoRelaxed, Immediate, Mailbox};
        match self {
            Self::Fifo => &[Fifo],
            Self::FifoRelaxed => &[FifoRelaxed, Fifo],
            Self::Mailbox => &[Mailbox, Fifo],
            Self::Immediate => &[Immediate, Mailbox, Fifo],
        }
    }

    /// The mode a surface that supports `supported` is configured with. wgpu does not report the resolution of its
    /// own automatic modes, so it is computed from the surface capabilities.
    pub(crate) fn resolve(self, supported: &[wgpu::PresentMode]) -> wgpu::PresentMode {
        self.preference().iter().copied().find(|mode| supported.contains(mode)).unwrap_or(wgpu::PresentMode::Fifo)
    }
}

#[cfg(test)]
mod tests {
    use wgpu::PresentMode::{Fifo, FifoRelaxed, Immediate, Mailbox};

    use super::*;

    /// A request resolves to itself when supported, else to the nearest supported mode below it; FIFO is the floor.
    #[test]
    fn a_request_falls_back_to_the_nearest_supported_mode_below_it() {
        fn check(request: PresentModeRequest, supported: &[wgpu::PresentMode], expected: wgpu::PresentMode) {
            assert_eq!(request.resolve(supported), expected, "{request:?} on {supported:?}");
        }
        let all = [Fifo, FifoRelaxed, Mailbox, Immediate];
        for (request, supported, expected) in [
            (PresentModeRequest::Fifo, &all[..], Fifo),
            (PresentModeRequest::Fifo, &[Fifo, Immediate], Fifo),
            (PresentModeRequest::FifoRelaxed, &all, FifoRelaxed),
            (PresentModeRequest::FifoRelaxed, &[Fifo, Mailbox, Immediate], Fifo),
            (PresentModeRequest::Mailbox, &all, Mailbox),
            (PresentModeRequest::Mailbox, &[Fifo, FifoRelaxed, Immediate], Fifo),
            (PresentModeRequest::Immediate, &all, Immediate),
            (PresentModeRequest::Immediate, &[Fifo, FifoRelaxed, Mailbox], Mailbox),
            (PresentModeRequest::Immediate, &[Fifo, FifoRelaxed], Fifo),
            (PresentModeRequest::Immediate, &[Fifo], Fifo),
        ] {
            check(request, supported, expected);
        }
    }
}
