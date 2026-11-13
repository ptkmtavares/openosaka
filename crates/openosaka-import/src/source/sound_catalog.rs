//! Source pack span tables (CONFIRMED): name, offset, size, sha256 of extracted member bytes.
//! Offsets/sizes read from the PE span tables at VA 0x4e50b0 / 0x4e51e0 by the static probe; the EXE is never read at runtime.

/// Span of one member inside a decoded sound pack.
pub struct Span {
    /// Member name.
    pub name: &'static str,
    /// Byte offset of the member in the decoded pack.
    pub offset: usize,
    /// Byte length of the member.
    pub size: usize,
    /// Lowercase hex SHA-256 of the member bytes.
    pub sha256: &'static str,
}

/// One sound pack: its file, decode key, encoded size and member spans.
pub struct Pack<'a> {
    /// Path of the archive, relative to the game directory.
    pub file: &'a str,
    /// Key word that decodes the archive.
    pub key: u32,
    /// Size of the encoded archive in bytes.
    pub bytes: usize,
    /// Members of the archive.
    pub spans: &'a [Span],
}

/// The `sound00` pack.
pub const SOUND00: Pack = Pack {
    file: "sound/sound00.bin",
    key: 0x6e5bc43d,
    bytes: 4294088,
    spans: &[
        Span {
            name: "AZU_005",
            offset: 0,
            size: 374148,
            sha256: "71e13668c9c4195274c9daced8336c373ecb985600c52e025f5997bb49c1af15",
        },
        Span {
            name: "BAKUHATU",
            offset: 374148,
            size: 867434,
            sha256: "8d9140dea0ae399e1afbcbc0606f094ae60ce6b270f1534f1645bfe12e3cfd3f",
        },
        Span {
            name: "CANSEL",
            offset: 1241582,
            size: 68210,
            sha256: "ef3fa65822320f850a2e586cf27b72f0824cf5edec4653fcbe37eb58afb7a6e1",
        },
        Span {
            name: "CHIME000",
            offset: 1309792,
            size: 263374,
            sha256: "5087d092a59c484863749ca6df6a4d94f17b39515deac8591edeb8bd00fc0be0",
        },
        Span {
            name: "CONGA1",
            offset: 1573166,
            size: 46790,
            sha256: "e95e2a673ad7cf569e89e20a3457a518c5c0340ae87332ca6aab1f5f61e4aab4",
        },
        Span {
            name: "CONGA2",
            offset: 1619956,
            size: 66636,
            sha256: "39daf066ec57c56aa389e00fc5cf708f07e606f882a35c7516fd309c0109a566",
        },
        Span {
            name: "CONGA3B",
            offset: 1686592,
            size: 51788,
            sha256: "9fcb338289cd624b9fd2fb79440fdc33fb4dc5ded140abe0da3d280b2499a1d0",
        },
        Span {
            name: "CONGA4",
            offset: 1738380,
            size: 45320,
            sha256: "eb3fb69e70e110fbded18d6fdebc48d4acb5d465145714d527988f678eff9974",
        },
        Span {
            name: "ESP_000",
            offset: 1783700,
            size: 74714,
            sha256: "247a38a9baf0f6627ced8b544dd2574acead4d3c41707d42b92a497a27ea9631",
        },
        Span {
            name: "ESP_001",
            offset: 1858414,
            size: 71192,
            sha256: "27c4cff732b476e2aa4e20a3d151d2d5881fe8fd0a32963116a937abae9d20ea",
        },
        Span {
            name: "GA",
            offset: 1929606,
            size: 23250,
            sha256: "45a672023077d451532dcbabd2ec2e6e7eef644fb206d80c91c1f93a0276b64f",
        },
        Span {
            name: "HANAUTA_1",
            offset: 1952856,
            size: 947128,
            sha256: "e63a01720847487560590fdc62f22fb4553d64b2f41a8c7b7254b53e20181a5b",
        },
        Span {
            name: "HELI2",
            offset: 2899984,
            size: 15440,
            sha256: "4f72af55465272d60cc557032df8d144f07c31c8be746d2c9b5c5d28a0e9ad61",
        },
        Span {
            name: "KETTEI",
            offset: 2915424,
            size: 50198,
            sha256: "79624138f80ea098505d9e1767c07133f681ea48d553fe50aa79c7164b27bc17",
        },
        Span {
            name: "KO",
            offset: 2965622,
            size: 22298,
            sha256: "ca627b2f8292a18644418ff899e263b710148c1da2356a6804b68fd148daacaf",
        },
        Span {
            name: "LF001_EL",
            offset: 2987920,
            size: 52188,
            sha256: "194a0ae81ecd5ffc0006fd0a3fb5238c97421eb0efe683b4eabf67aa508fdf97",
        },
        Span {
            name: "LF010_EL",
            offset: 3040108,
            size: 40544,
            sha256: "d96916f018b69cb8e6d7093a690ccf67371caff90fec7b3c6647e505aff0cd64",
        },
        Span {
            name: "OPEN",
            offset: 3080652,
            size: 78364,
            sha256: "1efb2c1e6084023a1bbe0ba51281db97fc637022510f0a26b97785fbf688c9e3",
        },
        Span {
            name: "OTAMA",
            offset: 3159016,
            size: 30240,
            sha256: "63086b302479cc490b64275f26201da4850c3a48e0b6bae3181bf738063887b5",
        },
        Span {
            name: "PITYA_1",
            offset: 3189256,
            size: 268532,
            sha256: "f787240b288357cd8bcaec70cc46a2d0021e6ef5270c9249e6f862e448f65d84",
        },
        Span {
            name: "PITYA_2",
            offset: 3457788,
            size: 207334,
            sha256: "06518cee53872809d7b9059ba746286b259b3c1aa5a15099804b63c90e98eb17",
        },
        Span {
            name: "REGISTER",
            offset: 3665122,
            size: 63556,
            sha256: "c948c9fc04f65dc061169321f3b5eca60be4a75b1882f50abb9ef783e8402427",
        },
        Span {
            name: "S_001",
            offset: 3728678,
            size: 58844,
            sha256: "aa0a90dab8bc3400e725f76af827e72252965650f39f29ce4e53605c93bcbf8a",
        },
        Span {
            name: "ZABAR",
            offset: 3787522,
            size: 506566,
            sha256: "5e913bdc1c45613461c30d8c2b35d904485dac62f44c449b6810909273b0ee0d",
        },
    ],
};

/// The `sound01` pack.
pub const SOUND01: Pack = Pack {
    file: "sound/sound01.bin",
    key: 0xfd832a74,
    bytes: 23195872,
    spans: &[Span {
        name: "ED_MIX_MASTER",
        offset: 0,
        size: 23195872,
        sha256: "e803b1288ec0ea4ddf148b8652e1ca600d902397a2800fd3aa1be6f3432c6aba",
    }],
};
