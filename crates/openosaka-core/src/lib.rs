//! Binary reads, math, HGA curve sampling, atomic file replacement and stack-buffer formatting.
//!
//! Modules: [`bytes`] (bounded little-endian reads), [`math`] (SDK matrix math and the vector helpers), [`curve`]
//! (cached HGA curves), [`fs`] (bounded reads and crash-safe replacement of a file or a directory), [`text`]
//! (`write!` into a fixed buffer, without allocating).
//! Depends on no other crate; no platform, GPU or scene code.
pub mod bytes;
pub mod curve;
pub mod fs;
pub mod math;
pub mod text;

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
    /// A 4x4 matrix whose determinant overflowed or is NaN, or whose reciprocal is infinite, has no usable inverse.
    NonFiniteDeterminant,
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyCurve { name } => write!(f, "curve {name}: no segments"),
            Self::SingularMatrix => f.write_str("matrix inverse: singular 4x4 matrix (zero determinant)"),
            Self::NonFiniteDeterminant => {
                f.write_str("matrix inverse: the determinant of the 4x4 matrix has no finite reciprocal")
            }
        }
    }
}

impl std::error::Error for CoreError {}
