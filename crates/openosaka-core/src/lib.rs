//! Math, HGA curve sampling, the progression view of saves and atomic file replacement shared by the other crates.
//!
//! Modules: [`math`] (bit-exact SDK matrix math and the vector helpers), [`curve`] (cached HGA curves), [`fs`]
//! (crash-safe replacement of a file or a directory), [`save`] (keyed item states and the progression view the native
//! save encodes). Depends on no other crate; no platform, GPU or scene code.
/// Precomputed HGA scalar curves with segment lookup and extrapolation.
pub mod curve;
pub mod fs;
/// Bit-exact SDK vector and matrix math.
pub mod math;
pub mod save;

/// Why a curve or a matrix operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// A curve was built from no segments.
    EmptyCurve {
        /// Name the curve was built with.
        name: String,
    },
    /// A 4x4 matrix with a zero determinant has no inverse.
    SingularMatrix,
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyCurve { name } => write!(f, "curve {name}: no segments"),
            Self::SingularMatrix => f.write_str("matrix inverse: singular 4x4 matrix (zero determinant)"),
        }
    }
}

impl std::error::Error for CoreError {}
