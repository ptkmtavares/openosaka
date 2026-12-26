//! The parameters of a queued command.
//!
//! The original's command queue carries them as text tokens, and its actions read them as text: `atof` prefixes, a
//! trailing `t` for ticks, and a few words (`infinit`, `last`, `continue`, `select`, `in`, `out`, the item and clothing
//! names). A [`Token`] keeps exactly that, without a heap allocation: a literal of the script table is its `&'static str`,
//! a float is the `f32` and prints as the original's `%f`, and text a caller supplies is copied into the token. A
//! [`Params`] is at most [`MAX_PARAMS`] tokens in an array, so a [`Command`](super::Command) is a plain `Copy` value and
//! queueing one allocates nothing.
use crate::controller::parse_float_prefix;
use crate::walk::Facing;
use openosaka_core::text::StackText;
use openosaka_rules::tokens;
use std::fmt::{self, Write as _};
use std::ops::Deref;

/// Most parameters a command carries: `fadeColor` has seven (two colours and the duration), every other command at most
/// three.
pub const MAX_PARAMS: usize = 8;
/// Longest text, in bytes, a caller can supply as one token: the longest word the game itself uses is an item key.
const INLINE_BYTES: usize = 23;
/// Bytes that hold the `%f` text of any finite `f32` (39 integer digits, a sign, the point and six decimals).
const FLOAT_TEXT_BYTES: usize = 48;

/// Why text cannot become [`Params`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamsError {
    /// More than [`MAX_PARAMS`] tokens.
    TooMany {
        /// How many were given.
        count: usize,
    },
    /// A token longer than the inline capacity (23 bytes).
    TooLong {
        /// Position of the token.
        index: usize,
        /// Its length in bytes.
        len: usize,
    },
}

impl fmt::Display for ParamsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooMany { count } => write!(f, "{count} parameters; a command takes at most {MAX_PARAMS}"),
            Self::TooLong { index, len } => {
                write!(f, "parameter {index} is {len} bytes; a token holds at most {INLINE_BYTES}")
            }
        }
    }
}

impl std::error::Error for ParamsError {}

/// One parameter of a command; see the module docs. Two are equal when their text is the same (whether a literal or a
/// copy), or when they are the same float.
#[derive(Clone, Copy)]
pub struct Token(Repr);

#[derive(Clone, Copy)]
enum Repr {
    /// A literal of the script table or the code.
    Static(&'static str),
    /// Text a caller supplied, `len` bytes of `bytes`.
    Inline { bytes: [u8; INLINE_BYTES], len: u8 },
    /// A float, printed `%f`: six decimals, the float promoted to double.
    Float(f32),
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Repr::Float(value) => write!(f, "{value:?}f32"),
            _ => write!(f, "{:?}", self.as_text().unwrap_or_default()),
        }
    }
}

impl PartialEq for Token {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Repr::Float(a), Repr::Float(b)) => a.to_bits() == b.to_bits(),
            (Repr::Float(_), _) | (_, Repr::Float(_)) => false,
            _ => self.as_text() == other.as_text(),
        }
    }
}

impl Token {
    /// A literal token.
    pub const fn text(text: &'static str) -> Self {
        Self(Repr::Static(text))
    }

    /// A float token; its text is the original's `%f`.
    pub const fn float(value: f32) -> Self {
        Self(Repr::Float(value))
    }

    /// A token holding a copy of `text`.
    ///
    /// # Errors
    /// `text` is longer than a token holds.
    pub fn copy_of(text: &str) -> Result<Self, ParamsError> {
        let len = text.len();
        let mut bytes = [0; INLINE_BYTES];
        bytes.get_mut(..len).ok_or(ParamsError::TooLong { index: 0, len })?.copy_from_slice(text.as_bytes());
        Ok(Self(Repr::Inline { bytes, len: len as u8 }))
    }

    /// The token's text, when it is text: a float has none of its own (it prints as `%f`), so it is no word.
    pub fn as_text(&self) -> Option<&str> {
        match &self.0 {
            Repr::Static(text) => Some(*text),
            // Only `copy_of` fills `bytes`, from a `&str`, so this is the text it was given.
            Repr::Inline { bytes, len } => {
                bytes.get(..usize::from(*len)).and_then(|bytes| std::str::from_utf8(bytes).ok())
            }
            Repr::Float(_) => None,
        }
    }

    pub(crate) fn routine_float(&self) -> Option<f32> {
        match self.0 {
            Repr::Float(value) => Some(value),
            _ => None,
        }
    }

    /// The `atof` prefix of the token (`0` when there is no number in front), as the original's setters read it. A float
    /// is read back from its `%f` text, so it carries the six decimals the original wrote.
    pub fn number(&self) -> f32 {
        match &self.0 {
            Repr::Float(value) => {
                let mut text = StackText::<FLOAT_TEXT_BYTES>::new();
                match write!(text, "{:.6}", f64::from(*value)) {
                    Ok(()) => parse_float_prefix(text.as_str()),
                    Err(fmt::Error) => 0.0,
                }
            }
            _ => self.as_text().map_or(0.0, parse_float_prefix),
        }
    }

    /// Whether the token ends in `t`: a count of ticks, as the clip setter reads it.
    pub fn is_ticks(&self) -> bool {
        self.as_text().is_some_and(|text| text.ends_with(tokens::MILLISECONDS))
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Repr::Float(value) => write!(f, "{:.6}", f64::from(*value)),
            _ => f.write_str(self.as_text().unwrap_or_default()),
        }
    }
}

/// The parameters of one command: [`MAX_PARAMS`] tokens at most, in an array. Two are equal when their tokens are.
#[derive(Clone, Copy)]
pub struct Params {
    tokens: [Token; MAX_PARAMS],
    len: usize,
}

impl PartialEq for Params {
    fn eq(&self, other: &Self) -> bool {
        self[..] == other[..]
    }
}

impl fmt::Debug for Params {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl Params {
    /// No parameters.
    pub const NONE: Self = Self { tokens: [Token::text(""); MAX_PARAMS], len: 0 };

    /// The literal `words` as tokens. Evaluated at compile time for the script table, where more than [`MAX_PARAMS`]
    /// words are a build error.
    #[expect(clippy::panic, reason = "evaluated at compile time: too many literals in the table is a build error")]
    pub const fn words(words: &[&'static str]) -> Self {
        let mut params = Self::NONE;
        if words.len() > MAX_PARAMS {
            panic!("a command takes at most MAX_PARAMS parameters");
        }
        while params.len < words.len() {
            params.tokens[params.len] = Token::text(words[params.len]);
            params.len += 1;
        }
        params
    }

    /// `values` as float tokens, each printed `%f`; a build error at compile time when there are more than
    /// [`MAX_PARAMS`].
    #[expect(clippy::panic, reason = "evaluated at compile time: too many literals in the table is a build error")]
    pub const fn floats(values: &[f32]) -> Self {
        let mut params = Self::NONE;
        if values.len() > MAX_PARAMS {
            panic!("a command takes at most MAX_PARAMS parameters");
        }
        while params.len < values.len() {
            params.tokens[params.len] = Token::float(values[params.len]);
            params.len += 1;
        }
        params
    }

    /// Tokens holding a copy of each of `texts`.
    ///
    /// # Errors
    /// More than [`MAX_PARAMS`] texts, or one longer than a token holds.
    pub fn copy_of<S: AsRef<str>>(texts: &[S]) -> Result<Self, ParamsError> {
        if texts.len() > MAX_PARAMS {
            return Err(ParamsError::TooMany { count: texts.len() });
        }
        let mut params = Self::NONE;
        for (index, text) in texts.iter().enumerate() {
            params.tokens[index] = Token::copy_of(text.as_ref()).map_err(|error| match error {
                ParamsError::TooLong { len, .. } => ParamsError::TooLong { index, len },
                other => other,
            })?;
            params.len = index + 1;
        }
        Ok(params)
    }

    pub(crate) fn from_tokens(tokens: &[Token]) -> Result<Self, ParamsError> {
        if tokens.len() > MAX_PARAMS {
            return Err(ParamsError::TooMany { count: tokens.len() });
        }
        let mut params = Self::NONE;
        params.tokens[..tokens.len()].copy_from_slice(tokens);
        params.len = tokens.len();
        Ok(params)
    }
}

impl Params {
    /// The way a clip has her face as it starts: after its length, [`HEADING`](tokens::HEADING) and degrees or
    /// [`TOWARD`](tokens::TOWARD), an `x` and a `z`.
    pub(crate) fn facing(&self) -> Option<Facing> {
        let at =
            self.iter().skip(1).position(|token| matches!(token.as_text(), Some(tokens::HEADING | tokens::TOWARD)))?
                + 1;
        let number = |after: usize| self.get(at + after).map(Token::number);
        Some(if self[at].as_text() == Some(tokens::HEADING) {
            Facing::Heading(number(1)?.to_radians())
        } else {
            Facing::Toward(number(1)?, number(2)?)
        })
    }

    /// Whether the tokens name a way to face without the numbers it takes, or before the length of the clip.
    pub(crate) fn has_broken_facing(&self) -> bool {
        let named = self.iter().position(|token| matches!(token.as_text(), Some(tokens::HEADING | tokens::TOWARD)));
        named.is_some_and(|at| {
            let wanted = if self[at].as_text() == Some(tokens::HEADING) { 1 } else { 2 };
            let numbers = &self[at + 1..];
            at == 0 || numbers.len() != wanted || numbers.iter().any(|token| token.routine_float().is_none())
        })
    }
}

impl Default for Params {
    fn default() -> Self {
        Self::NONE
    }
}

impl Deref for Params {
    type Target = [Token];

    fn deref(&self) -> &[Token] {
        &self.tokens[..self.len]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_float_token_prints_and_reads_back_as_the_original_formats_it() {
        let token = Token::float(12.345_679);
        assert_eq!(token.to_string(), format!("{:.6}", f64::from(12.345_679_f32)));
        assert_eq!(token.number(), parse_float_prefix(&format!("{:.6}", f64::from(12.345_679_f32))));
        assert_eq!(token.as_text(), None);
        assert!(!token.is_ticks());
        assert_eq!(Token::float(f32::NAN).number(), 0.0);
        assert_eq!(Token::float(f32::MAX).to_string(), format!("{:.6}", f64::from(f32::MAX)));
        assert_eq!(Token::float(-0.5).number(), -0.5);
    }

    #[test]
    fn text_keeps_its_words_and_its_tick_suffix() {
        for (text, number, ticks) in
            [("10000t", 10000.0, true), ("last", 0.0, true), ("-3.5", -3.5, false), ("", 0.0, false)]
        {
            for token in [Token::text(text), Token::copy_of(text).unwrap()] {
                assert_eq!(token.as_text(), Some(text));
                assert_eq!(token.number(), number, "{text}");
                assert_eq!(token.is_ticks(), ticks, "{text}");
                assert_eq!(token.to_string(), text);
            }
        }
    }

    #[test]
    fn decimal_prefixes_stop_at_the_first_invalid_character() {
        for (text, expected) in [
            (" \t\u{b}-1.25e+2tail", -125.0),
            ("+.5E-1t", 0.05),
            ("1.2.3", 1.2),
            ("1e+", 1.0),
            ("1e-", 1.0),
            ("1e", 1.0),
            (".", 0.0),
            ("-x", 0.0),
            ("42t", 42.0),
            ("3.", 3.0),
        ] {
            assert_eq!(Token::copy_of(text).unwrap().number(), expected, "{text:?}");
        }
    }

    #[test]
    fn supplied_text_longer_than_a_token_is_refused() {
        assert!(Token::copy_of(&"a".repeat(INLINE_BYTES)).is_ok());
        assert_eq!(
            Params::copy_of(&["ok", &"a".repeat(INLINE_BYTES + 1)]),
            Err(ParamsError::TooLong { index: 1, len: INLINE_BYTES + 1 })
        );
        assert_eq!(Params::copy_of(&["x"; MAX_PARAMS + 1]), Err(ParamsError::TooMany { count: MAX_PARAMS + 1 }));
        let all = Params::copy_of(&["a"; MAX_PARAMS]).unwrap();
        assert_eq!(all.len(), MAX_PARAMS);
    }

    #[test]
    fn params_are_a_slice_of_their_tokens() {
        let params = Params::words(&["1", "continue"]);
        assert_eq!(params.len(), 2);
        assert_eq!(params.get(1).and_then(Token::as_text), Some("continue"));
        assert!(Params::NONE.is_empty());
        let floats = Params::floats(&[0.0, 30.0]);
        assert_eq!(floats.iter().map(ToString::to_string).collect::<Vec<_>>(), ["0.000000", "30.000000"]);
        let copy = Params::copy_of(&["1", "continue"]).unwrap();
        assert_eq!(copy.iter().map(Token::as_text).collect::<Vec<_>>(), [Some("1"), Some("continue")]);
        assert_eq!(copy, params);
    }
}
