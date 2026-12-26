//! The words of the commands a script queues: the two commands the game runs without an action object, and the
//! parameters read as words. The simulation reads them from here and the reference page names them from here.

/// The command that blends from the pose she is in into what follows: a start and a length in ticks.
pub const BLEND: &str = "blend";
/// The hidden-content command that shows a face for a while: a delay in milliseconds, then pairs of a face and
/// milliseconds. Like [`BLEND`] it is queued without a registry lookup, and the controller starts it together with the
/// next action. Not in the original.
pub const FACE: &str = "face";
/// A clip that plays until something interrupts it.
pub const INFINITE: &str = "infinit";
/// A clip shown at its last frame.
pub const LAST: &str = "last";
/// A clip or a walk that goes on from where its command last stopped.
pub const CONTINUE: &str = "continue";
/// The way she faces as a clip starts, in degrees about the vertical: 0 looks along `z`, 90 along `x`. Not in the
/// original.
pub const HEADING: &str = "heading";
/// The `x` and `z` she faces as a clip starts. Not in the original.
pub const TOWARD: &str = "toward";
/// What ends a time given in milliseconds, as in `500t`.
pub const MILLISECONDS: char = 't';
/// The `changeAcce` that draws the accessories to wear.
pub const SELECT: &str = "select";
/// The `roomOut` that shows her.
pub const IN: &str = "in";
/// The `roomOut` that hides her.
pub const OUT: &str = "out";
