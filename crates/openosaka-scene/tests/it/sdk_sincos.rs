use openosaka_core::math::sdk_sincos;

/// Expected words come from the generic interpreter of original `004986a0` instructions and
/// PE constants that reproduced all captured walk-prepare products (motion-prepare-trace-20261007-02).
/// The first 12 angles are the captured walk yaws (libm differs on 5); the rest are edges.
#[test]
fn sdk_sincos_matches_original_packed_arithmetic() {
    for (angle, cos, sin) in [
        (0x3fc90fd8u32, 0x34a8885au32, 0x3f800000u32),
        (0x402d2766, 0xbf680b3f, 0x3ed8416c),
        (0x402d2767, 0xbf680b40, 0x3ed84164),
        (0x402d2768, 0xbf680b42, 0x3ed8415e),
        (0x402d2769, 0xbf680b44, 0x3ed84157),
        (0x402d276a, 0xbf680b46, 0x3ed8414f),
        (0x402d276b, 0xbf680b47, 0x3ed84148),
        (0x402d276c, 0xbf680b49, 0x3ed84140),
        (0x402d276d, 0xbf680b4a, 0x3ed84139),
        (0x402d276e, 0xbf680b4c, 0x3ed84132),
        (0x402d276f, 0xbf680b4e, 0x3ed8412b),
        (0x402d2770, 0xbf680b50, 0x3ed84124),
        (0x00000000, 0x3f800000, 0x00000000),
        (0x80000000, 0x3f800000, 0x80000000),
        (0x3f800000, 0x3f0a5140, 0x3f576aa4),
        (0xbf800000, 0x3f0a5140, 0xbf576aa4),
        (0x40490fdb, 0xbf800000, 0xb3bbbd2e),
        (0xc0490fdb, 0xbf800000, 0x33bbbd2e),
        (0x3fc90fdb, 0xb33bbd2e, 0x3f800000),
        (0x40c90fdb, 0x3f800000, 0x343bbd2e),
        (0x42c80000, 0x3f5cc0ee, 0xbf01a12e),
        (0xc49a5000, 0xbf7d4796, 0xbe14e299),
        (0x322bcc77, 0x3f800000, 0x322bcc77),
    ] {
        let (c, s) = sdk_sincos(f32::from_bits(angle));
        assert_eq!((c.to_bits(), s.to_bits()), (cos, sin), "angle {angle:#010x}");
    }
}
