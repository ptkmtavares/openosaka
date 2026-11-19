//! Helpers of the `legacy_save` tests shared by the tier-1 and tier-2 cases.

/// Legacy bytes with one record per entry: `(unicode, key bytes, key units, status)`.
pub(crate) fn legacy(records: &[(bool, &[u8], u8, u32)]) -> Vec<u8> {
    let mut bytes = 0x10000u32.to_le_bytes().to_vec();
    for word in [0x44d6_fb8du32, 0x419a_c724, 0x4234_74b1, 0x4202_e474] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.extend_from_slice(&7940u32.to_le_bytes());
    bytes.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for &(unicode, key, units, status) in records {
        if unicode {
            bytes.extend_from_slice(&[0xff, 0xfe, 0xff]);
        }
        bytes.push(units);
        bytes.extend_from_slice(key);
        bytes.extend_from_slice(&status.to_le_bytes());
    }
    bytes
}
