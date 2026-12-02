//! The rule for the names the user gives to the things we keep in a folder of ours: presets and saves.

/// Names that Windows opens as devices whatever their extension: a file or folder of that name could block a read.
const WINDOWS_DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
/// Windows devices named with a number: `com1`..`com9` and `lpt1`..`lpt9`.
const WINDOWS_NUMBERED_DEVICES: [&str; 2] = ["com", "lpt"];
/// Leaves room for extensions and temporary suffixes within common filesystem component limits.
pub(crate) const MAX_NAME_LEN: usize = 64;

/// Whether `name` is at most 64 lowercase ASCII letters, digits, `-` and `_`, starting with a letter or digit, and
/// not a Windows device name.
pub(crate) fn is_name(name: &str) -> bool {
    name.len() <= MAX_NAME_LEN
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && !is_windows_device(name)
}

/// `con`, `prn`, `aux`, `nul`, `com1`..`com9` and `lpt1`..`lpt9`.
fn is_windows_device(name: &str) -> bool {
    WINDOWS_DEVICES.contains(&name)
        || WINDOWS_NUMBERED_DEVICES
            .iter()
            .any(|prefix| name.strip_prefix(prefix).is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9'])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_length_is_bounded() {
        assert!(is_name(&"a".repeat(MAX_NAME_LEN)));
        assert!(!is_name(&"a".repeat(MAX_NAME_LEN + 1)));
    }
}
