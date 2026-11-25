//! The settings one frontend reads: the shared values, the tables of a frontend and the writer that keeps them.
#![expect(clippy::unwrap_used, reason = "the tests parse literal settings, which cannot fail")]

mod surfaces;
