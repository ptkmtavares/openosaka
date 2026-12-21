//! Guarded vertex-colour corrections for the built-in room.

const ROOM_MASK: u32 = 0x0813;
const ROOM_STRIDE: usize = 48;
const COLOR_OFFSET: usize = 24;

struct Correction {
    vertex: usize,
    original: [u32; 3],
    replacement: [u32; 3],
}

// roomShape, room_m2
const GEOMETRY_2: &[Correction] = &[
    Correction {
        vertex: 3,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d7],
        replacement: [0x3f2aaaab, 0x3f2cacad, 0x3f2dadad],
    },
    Correction {
        vertex: 5,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d6],
        replacement: [0x3f29a9aa, 0x3f2babac, 0x3f2cacad],
    },
    Correction {
        vertex: 6,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d7],
        replacement: [0x3f2dadae, 0x3f2fafb0, 0x3f30b0b1],
    },
    Correction {
        vertex: 7,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d7],
        replacement: [0x3f2eaeaf, 0x3f30b0b1, 0x3f31b1b2],
    },
    Correction {
        vertex: 8,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d7],
        replacement: [0x3f29a9aa, 0x3f2aaaab, 0x3f2babac],
    },
    Correction {
        vertex: 67,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3f008ac9, 0x3f056941, 0x3f0a47b9],
    },
    Correction {
        vertex: 96,
        original: [0x3e70f0f1, 0x3e7cfcfd, 0x3e848485],
        replacement: [0x3edcf16d, 0x3ee71007, 0x3eedcf18],
    },
    Correction {
        vertex: 97,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3eef5ae1, 0x3efa515c, 0x3f00d02d],
    },
    Correction {
        vertex: 98,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3f0232d7, 0x3f082972, 0x3f0c232e],
    },
    Correction {
        vertex: 100,
        original: [0x3ec6c6c7, 0x3ecececf, 0x3ed4d4d5],
        replacement: [0x3f008ac9, 0x3f056941, 0x3f0a47b9],
    },
    Correction {
        vertex: 101,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3efbc896, 0x3f02a910, 0x3f076dd5],
    },
    Correction {
        vertex: 104,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3ef92219, 0x3f0148f7, 0x3f0600e3],
    },
    Correction {
        vertex: 105,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3f1d4118, 0x3f1f056d, 0x3f1fe797],
    },
    Correction {
        vertex: 106,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d7],
        replacement: [0x3f4bcbcc, 0x3f4dcdcd, 0x3f4ececf],
    },
    Correction {
        vertex: 107,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3f038384, 0x3f09898a, 0x3f0d8d8e],
    },
    Correction {
        vertex: 108,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d7],
        replacement: [0x3f3cbcbd, 0x3f3ebebf, 0x3f3fbfc0],
    },
    Correction {
        vertex: 111,
        original: [0x3e68e8e9, 0x3e7cfcfd, 0x3e888889],
        replacement: [0x3f2cb1d1, 0x3f2da366, 0x3f2e94fb],
    },
    Correction {
        vertex: 112,
        original: [0x3e68e8e9, 0x3e7cfcfd, 0x3e888889],
        replacement: [0x3f36b6b7, 0x3f37b7b8, 0x3f38b8b9],
    },
    Correction {
        vertex: 113,
        original: [0x3e68e8e9, 0x3e7cfcfd, 0x3e888889],
        replacement: [0x3f038384, 0x3f09898a, 0x3f0d8d8e],
    },
    Correction {
        vertex: 115,
        original: [0x3e68e8e9, 0x3e7cfcfd, 0x3e888889],
        replacement: [0x3f00e22a, 0x3f06c959, 0x3f0ab8ce],
    },
    Correction {
        vertex: 116,
        original: [0x3e68e8e9, 0x3e7cfcfd, 0x3e888889],
        replacement: [0x3f263fda, 0x3f272726, 0x3f280e74],
    },
    Correction {
        vertex: 118,
        original: [0x3e68e8e9, 0x3e7cfcfd, 0x3e888889],
        replacement: [0x3ef92219, 0x3f0148f7, 0x3f0600e3],
    },
    Correction {
        vertex: 119,
        original: [0x3e68e8e9, 0x3e7cfcfd, 0x3e888889],
        replacement: [0x3eecb987, 0x3ef7912c, 0x3efecb99],
    },
    Correction {
        vertex: 120,
        original: [0x3e68e8e9, 0x3e7cfcfd, 0x3e888889],
        replacement: [0x3ed95436, 0x3ee18fa5, 0x3ee9cb13],
    },
    Correction {
        vertex: 125,
        original: [0x3e048485, 0x3e0c8c8d, 0x3e109091],
        replacement: [0x3e3ababb, 0x3e44c4c5, 0x3e4cccce],
    },
    Correction {
        vertex: 129,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3f048485, 0x3f09898a, 0x3f0e8e8f],
    },
    Correction {
        vertex: 130,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d7],
        replacement: [0x3f71f1f1, 0x3f72f2f3, 0x3f73f3f3],
    },
    Correction {
        vertex: 131,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3f048485, 0x3f09898a, 0x3f0e8e8f],
    },
    Correction {
        vertex: 133,
        original: [0x3ea6a6a7, 0x3eaeaeaf, 0x3eb4b4b5],
        replacement: [0x3f048485, 0x3f09898a, 0x3f0e8e8f],
    },
    Correction {
        vertex: 134,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d7],
        replacement: [0x3f69e9ea, 0x3f6aeaeb, 0x3f6bebec],
    },
    Correction {
        vertex: 137,
        original: [0x3e70f0f1, 0x3e7cfcfd, 0x3e848485],
        replacement: [0x3e3ababb, 0x3e44c4c5, 0x3e4cccce],
    },
    Correction {
        vertex: 141,
        original: [0x3f048485, 0x3f09898a, 0x3f0e8e8f],
        replacement: [0x3f159596, 0x3f19999a, 0x3f1d9d9e],
    },
    Correction {
        vertex: 142,
        original: [0x3eb4b4b5, 0x3ec8c8c9, 0x3ed6d6d7],
        replacement: [0x3f77f7f8, 0x3f78f8fa, 0x3f79f9fa],
    },
];

// roomShape, room_m4
const GEOMETRY_4: &[Correction] = &[
    Correction {
        vertex: 44,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f33b3b4, 0x3f19999a, 0x3f20a0a1],
    },
    Correction {
        vertex: 45,
        original: [0x3e60e0e1, 0x3e60e0e1, 0x3e70f0f1],
        replacement: [0x3f4ccccd, 0x3f3ebebf, 0x3f3fbfc0],
    },
    Correction {
        vertex: 46,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f31fecc, 0x3f18720c, 0x3f1ef893],
    },
    Correction {
        vertex: 47,
        original: [0x3e60e0e1, 0x3e60e0e1, 0x3e70f0f1],
        replacement: [0x3f3ebebf, 0x3f30b0b1, 0x3f31b1b3],
    },
    Correction {
        vertex: 48,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f2a2507, 0x3f13227f, 0x3f1759ea],
    },
    Correction {
        vertex: 49,
        original: [0x3e60e0e1, 0x3e60e0e1, 0x3e70f0f1],
        replacement: [0x3f119192, 0x3f028283, 0x3efefeff],
    },
    Correction {
        vertex: 50,
        original: [0x3e808081, 0x3e808081, 0x3e828283],
        replacement: [0x3efd4a18, 0x3ee3164a, 0x3eddd8ba],
    },
    Correction {
        vertex: 91,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3efafafb, 0x3eeaeaeb, 0x3edcdcdd],
    },
    Correction {
        vertex: 92,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1f1f1f, 0x3f0a8a8b, 0x3f09898a],
    },
    Correction {
        vertex: 93,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f36b6b7, 0x3f2babac, 0x3f21a1a2],
    },
    Correction {
        vertex: 94,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f40c0c1, 0x3f1f9fa0, 0x3f24a4a5],
    },
    Correction {
        vertex: 95,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f36b6b7, 0x3f2babac, 0x3f21a1a2],
    },
    Correction {
        vertex: 108,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f34b4b5, 0x3f2aaaab, 0x3f2dadae],
    },
    Correction {
        vertex: 109,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f26a6a7, 0x3f109091, 0x3f149495],
    },
    Correction {
        vertex: 110,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f3fbfc0, 0x3f38b8b9, 0x3f3bbbbc],
    },
    Correction {
        vertex: 111,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f51d1d2, 0x3f39b9ba, 0x3f3ebebf],
    },
    Correction {
        vertex: 112,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f5cdcdd, 0x3f51d1d2, 0x3f52d2d3],
    },
    Correction {
        vertex: 117,
        original: [0x3ed4d4d5, 0x3ed4d4d5, 0x3ee4e4e5],
        replacement: [0x3f61e1e2, 0x3f61e1e2, 0x3f69e9ea],
    },
    Correction {
        vertex: 118,
        original: [0x3ed4d4d5, 0x3ed4d4d5, 0x3ee4e4e5],
        replacement: [0x3f5fdfe0, 0x3f58d8d9, 0x3f5ededf],
    },
    Correction {
        vertex: 119,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f545454, 0x3f424242, 0x3f47c7c8],
    },
    Correction {
        vertex: 120,
        original: [0x3ed4d4d5, 0x3ed4d4d5, 0x3ee4e4e5],
        replacement: [0x3f51d1d2, 0x3f40c0c1, 0x3f48c8c9],
    },
    Correction {
        vertex: 121,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f45c5c6, 0x3f24a4a5, 0x3f2eaeaf],
    },
    Correction {
        vertex: 122,
        original: [0x3ed4d4d5, 0x3ed4d4d5, 0x3ee4e4e5],
        replacement: [0x3f52d2d3, 0x3f3cbcbd, 0x3f44c4c5],
    },
    Correction {
        vertex: 123,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f45c5c6, 0x3f24a4a5, 0x3f2eaeaf],
    },
    Correction {
        vertex: 124,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f53b26a, 0x3f45c858, 0x3f48c3a5],
    },
    Correction {
        vertex: 125,
        original: [0x3ed4d4d5, 0x3ed4d4d5, 0x3ee4e4e5],
        replacement: [0x3f5ededf, 0x3f58d8d9, 0x3f5dddde],
    },
    Correction {
        vertex: 126,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f49494a, 0x3f2e2e2e, 0x3f363636],
    },
    Correction {
        vertex: 127,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f4ccccd, 0x3f37b7b8, 0x3f3dbdbe],
    },
    Correction {
        vertex: 128,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f55d5d5, 0x3f47c7c8, 0x3f4acacb],
    },
    Correction {
        vertex: 129,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f4ccccd, 0x3f37b7b8, 0x3f3dbdbe],
    },
    Correction {
        vertex: 154,
        original: [0x3e64e4e5, 0x3e64e4e5, 0x3e70f0f1],
        replacement: [0x3f26a6a7, 0x3f1c9c9d, 0x3f1f9fa0],
    },
    Correction {
        vertex: 155,
        original: [0x3e64e4e5, 0x3e64e4e5, 0x3e70f0f1],
        replacement: [0x3f149495, 0x3f0c8c8d, 0x3f0e8e8f],
    },
    Correction {
        vertex: 156,
        original: [0x3e64e4e5, 0x3e64e4e5, 0x3e70f0f1],
        replacement: [0x3f028283, 0x3ed8d8d9, 0x3ee6e6e7],
    },
    Correction {
        vertex: 157,
        original: [0x3e64e4e5, 0x3e64e4e5, 0x3e70f0f1],
        replacement: [0x3ee84eb6, 0x3ec0fe6f, 0x3ecd80b4],
    },
    Correction {
        vertex: 158,
        original: [0x3e44c4c5, 0x3e44c4c5, 0x3e54d4d5],
        replacement: [0x3eebebec, 0x3edcd295, 0x3ecf9c69],
    },
    Correction {
        vertex: 159,
        original: [0x3e44c4c5, 0x3e44c4c5, 0x3e54d4d5],
        replacement: [0x3f21a1a2, 0x3f179798, 0x3f1a9a9b],
    },
    Correction {
        vertex: 160,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3efafafb, 0x3eeaeaeb, 0x3edcdcdd],
    },
    Correction {
        vertex: 161,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f36b6b7, 0x3f2babac, 0x3f21a1a2],
    },
];

// roomShape, room_m6
const GEOMETRY_6: &[Correction] = &[
    Correction {
        vertex: 0,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3ef8f8f9, 0x3ef2f2f3, 0x3eeeeeef],
    },
    Correction {
        vertex: 1,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f159596, 0x3f179798, 0x3f189899],
    },
    Correction {
        vertex: 2,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3ef8f8f9, 0x3ef4f4f5, 0x3ef6f6f7],
    },
    Correction {
        vertex: 3,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1c9c9d, 0x3f1b9b9c, 0x3f1c9c9d],
    },
    Correction {
        vertex: 22,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f09898a, 0x3f078788, 0x3f078788],
    },
    Correction {
        vertex: 23,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f09898a, 0x3f008081, 0x3f018182],
    },
    Correction {
        vertex: 24,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f06c959, 0x3f04d19f, 0x3f04d19f],
    },
    Correction {
        vertex: 25,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f06c959, 0x3efbdd26, 0x3efdd4e0],
    },
    Correction {
        vertex: 26,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f02a910, 0x3f00c0c1, 0x3f00c0c1],
    },
    Correction {
        vertex: 27,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f02a910, 0x3ef4275c, 0x3ef60faa],
    },
    Correction {
        vertex: 45,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f139394, 0x3f149495, 0x3f159596],
    },
    Correction {
        vertex: 46,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1b9b9c, 0x3f1b9b9c, 0x3f1e9e9f],
    },
    Correction {
        vertex: 47,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f139394, 0x3f149495, 0x3f159596],
    },
    Correction {
        vertex: 48,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1b9b9c, 0x3f1b9b9c, 0x3f1e9e9f],
    },
    Correction {
        vertex: 49,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f179798, 0x3f181818, 0x3f189899],
    },
    Correction {
        vertex: 50,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1d1d1e, 0x3f1c9c9d, 0x3f1f1f20],
    },
    Correction {
        vertex: 71,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1e9e9f, 0x3f1d9d9e, 0x3f1f9fa0],
    },
    Correction {
        vertex: 72,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1b9b9c, 0x3f1b9b9c, 0x3f1b9b9c],
    },
    Correction {
        vertex: 73,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1e9e9f, 0x3f1d9d9e, 0x3f1f9fa0],
    },
    Correction {
        vertex: 74,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1b9b9c, 0x3f1b9b9c, 0x3f1b9b9c],
    },
    Correction {
        vertex: 75,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f1d1d1e, 0x3f1c9c9d, 0x3f1f1f20],
    },
    Correction {
        vertex: 76,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f179798, 0x3f181818, 0x3f189899],
    },
    Correction {
        vertex: 106,
        original: [0x3e8e8e8f, 0x3e8a8a8b, 0x3e8e8e8f],
        replacement: [0x3ef8f8f9, 0x3ef4f4f5, 0x3ef8f8f9],
    },
    Correction {
        vertex: 108,
        original: [0x3e9e9e9f, 0x3e9c9c9d, 0x3e9c9c9d],
        replacement: [0x3eef037e, 0x3eeb2899, 0x3eef037e],
    },
    Correction {
        vertex: 121,
        original: [0x3e808081, 0x3e808081, 0x3e828283],
        replacement: [0x3ef5f5f6, 0x3ef20681, 0x3ef5f5f6],
    },
    Correction {
        vertex: 122,
        original: [0x3e808081, 0x3e808081, 0x3e828283],
        replacement: [0x3efafafb, 0x3ef6f6f7, 0x3efafafb],
    },
    Correction {
        vertex: 123,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f02a910, 0x3f00c0c1, 0x3f00c0c1],
    },
    Correction {
        vertex: 124,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f02a910, 0x3ef4275c, 0x3ef60faa],
    },
    Correction {
        vertex: 137,
        original: [0x3e5cdcdd, 0x3e5cdcdd, 0x3e60e0e1],
        replacement: [0x3ec4c4c5, 0x3ebedd96, 0x3ebce5dc],
    },
    Correction {
        vertex: 138,
        original: [0x3e9e9e9f, 0x3e9c9c9d, 0x3e9c9c9d],
        replacement: [0x3eef037e, 0x3eeb2899, 0x3eef037e],
    },
    Correction {
        vertex: 139,
        original: [0x3e5cdcdd, 0x3e5cdcdd, 0x3e60e0e1],
        replacement: [0x3ec8c8c9, 0x3ec2c2c3, 0x3ec0c0c1],
    },
    Correction {
        vertex: 140,
        original: [0x3e8e8e8f, 0x3e8a8a8b, 0x3e8e8e8f],
        replacement: [0x3ef8f8f9, 0x3ef4f4f5, 0x3ef8f8f9],
    },
    Correction {
        vertex: 141,
        original: [0x3e909091, 0x3e8c8c8d, 0x3e909091],
        replacement: [0x3efafafb, 0x3ef6f6f7, 0x3efafafb],
    },
    Correction {
        vertex: 142,
        original: [0x3e989899, 0x3e969697, 0x3e969697],
        replacement: [0x3ef5f5f6, 0x3ef20681, 0x3ef5f5f6],
    },
    Correction {
        vertex: 143,
        original: [0x3e5cdcdd, 0x3e5cdcdd, 0x3e60e0e1],
        replacement: [0x3ec8c8c9, 0x3ec2c2c3, 0x3ec0c0c1],
    },
    Correction {
        vertex: 144,
        original: [0x3e5cdcdd, 0x3e5cdcdd, 0x3e60e0e1],
        replacement: [0x3ec4c4c5, 0x3ebedd96, 0x3ebce5dc],
    },
    Correction {
        vertex: 157,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f169697, 0x3f109091, 0x3f109091],
    },
    Correction {
        vertex: 158,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f139394, 0x3f0dac65, 0x3f0dac65],
    },
    Correction {
        vertex: 159,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f119bda, 0x3f109ffd, 0x3f0ea842],
    },
    Correction {
        vertex: 160,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f0d8d8e, 0x3f07e40d, 0x3f07e40d],
    },
    Correction {
        vertex: 161,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f02c031, 0x3f01de07, 0x3f0019b4],
    },
    Correction {
        vertex: 162,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f048485, 0x3efe6f14, 0x3efe6f14],
    },
    Correction {
        vertex: 163,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f149495, 0x3f139394, 0x3f119192],
    },
    Correction {
        vertex: 184,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f02c031, 0x3f01de07, 0x3f0019b4],
    },
    Correction {
        vertex: 185,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3eeac1cd, 0x3ee92bbc, 0x3ee5ff9a],
    },
    Correction {
        vertex: 186,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3eededef, 0x3ee46989, 0x3ee46989],
    },
    Correction {
        vertex: 187,
        original: [0x3e44c4c5, 0x3e44c4c5, 0x3e54d4d5],
        replacement: [0x3ed8ed69, 0x3ed7762f, 0x3ed487bc],
    },
    Correction {
        vertex: 188,
        original: [0x3e44c4c5, 0x3e44c4c5, 0x3e54d4d5],
        replacement: [0x3edbdbdc, 0x3ed31082, 0x3ed31082],
    },
    Correction {
        vertex: 189,
        original: [0x3eb0b0b1, 0x3eb0b0b1, 0x3ebebebf],
        replacement: [0x3f048485, 0x3efe6f14, 0x3efe6f14],
    },
];

// tansuShape, tansu_m0
const GEOMETRY_7: &[Correction] = &[
    Correction {
        vertex: 252,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3f20a0a1, 0x3f30b0b1, 0x3f3ebebf],
    },
    Correction {
        vertex: 253,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3f068687, 0x3f139394, 0x3f20a0a1],
    },
    Correction {
        vertex: 256,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3f088889, 0x3f159596, 0x3f21a1a2],
    },
    Correction {
        vertex: 257,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3eececed, 0x3f028283, 0x3f0e8e8f],
    },
    Correction {
        vertex: 268,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3ee2e2e3, 0x3ef8f8f9, 0x3f088889],
    },
    Correction {
        vertex: 269,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3ecececf, 0x3ee4e4e5, 0x3efafafb],
    },
    Correction {
        vertex: 272,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3f26a6a7, 0x3f37b7b8, 0x3f44c4c5],
    },
    Correction {
        vertex: 273,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3f26a6a7, 0x3f37b7b8, 0x3f44c4c5],
    },
    Correction {
        vertex: 276,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3f20a0a1, 0x3f30b0b1, 0x3f3ebebf],
    },
    Correction {
        vertex: 277,
        original: [0x3ea4a4a5, 0x3ea4a4a5, 0x3ea4a4a5],
        replacement: [0x3f068687, 0x3f139394, 0x3f20a0a1],
    },
];

// KyoudaiShape, kyoudai_Kyoudai_m1
const GEOMETRY_26: &[Correction] = &[
    Correction {
        vertex: 37,
        original: [0x3ee8e8e9, 0x3eeeeeef, 0x3f078788],
        replacement: [0x3f44c4c5, 0x3f44c4c5, 0x3f51d1d2],
    },
    Correction {
        vertex: 39,
        original: [0x3e969697, 0x3e9a9a9b, 0x3eaeaeaf],
        replacement: [0x3f800000, 0x3f800000, 0x3f800000],
    },
];

// TvStandShape, TvStand_m2
const GEOMETRY_33: &[Correction] = &[
    Correction {
        vertex: 7,
        original: [0x3eb2b2c0, 0x3eaeae9f, 0x3eacacb0],
        replacement: [0x3ef270f3, 0x3eee81c5, 0x3eed2521],
    },
    Correction {
        vertex: 8,
        original: [0x3eb2b2c0, 0x3eaeae9f, 0x3eacacb0],
        replacement: [0x3f1505ef, 0x3f138e0d, 0x3f13b220],
    },
    Correction {
        vertex: 9,
        original: [0x3efefef8, 0x3ef8f909, 0x3ef8f909],
        replacement: [0x3f33a7fa, 0x3f330251, 0x3f3431ae],
    },
    Correction {
        vertex: 11,
        original: [0x3eb2b2c0, 0x3eaeae9f, 0x3eacacb0],
        replacement: [0x3f06e61b, 0x3f046270, 0x3f03b415],
    },
    Correction {
        vertex: 12,
        original: [0x3eb2b2c0, 0x3eaeae9f, 0x3eacacb0],
        replacement: [0x3f1965e8, 0x3f17c139, 0x3f17e549],
    },
    Correction {
        vertex: 13,
        original: [0x3efefef8, 0x3ef8f909, 0x3ef8f909],
        replacement: [0x3f359595, 0x3f34dc2d, 0x3f360b89],
    },
    Correction {
        vertex: 62,
        original: [0x3e3cbccf, 0x3e54d4cc, 0x3e808073],
        replacement: [0x3eaeae9f, 0x3eb6b6bf, 0x3ec6c6bd],
    },
    Correction {
        vertex: 63,
        original: [0x3e149492, 0x3e20a0b2, 0x3e38b8ae],
        replacement: [0x3e9d36c2, 0x3ea47146, 0x3eb2e610],
    },
    Correction {
        vertex: 64,
        original: [0x3e3cbccf, 0x3e54d4cc, 0x3e808073],
        replacement: [0x3e8302f7, 0x3e89090f, 0x3e95150e],
    },
    Correction {
        vertex: 65,
        original: [0x3e3cbccf, 0x3e54d4cc, 0x3e808073],
        replacement: [0x3e8302f7, 0x3e89090f, 0x3e95150e],
    },
    Correction {
        vertex: 67,
        original: [0x3e149492, 0x3e20a0b2, 0x3e38b8ae],
        replacement: [0x3e9d36c2, 0x3ea47146, 0x3eb2e610],
    },
    Correction {
        vertex: 68,
        original: [0x3e3cbccf, 0x3e54d4cc, 0x3e808073],
        replacement: [0x3e748e12, 0x3e7fcca5, 0x3e8b24b8],
    },
    Correction {
        vertex: 69,
        original: [0x3e2cac8e, 0x3e40c0ad, 0x3e64e4c9],
        replacement: [0x3e748e12, 0x3e7fcca5, 0x3e8b24b8],
    },
];

// deskShape2003, desk2003_m0
const GEOMETRY_35: &[Correction] = &[
    Correction {
        vertex: 28,
        original: [0x3e38b8ae, 0x3e40c0ad, 0x3e5cdcca],
        replacement: [0x3ed463b7, 0x3edc9f29, 0x3ef2068c],
    },
    Correction {
        vertex: 29,
        original: [0x3ed4d4cc, 0x3edededb, 0x3efefef8],
        replacement: [0x3f01817c, 0x3f068683, 0x3f13939a],
    },
    Correction {
        vertex: 30,
        original: [0x3ea2a2a1, 0x3ea8a8b1, 0x3ec2c2bd],
        replacement: [0x3f01817c, 0x3f068683, 0x3f13939a],
    },
    Correction {
        vertex: 61,
        original: [0x3e38b8ad, 0x3e40c0ad, 0x3e5cdccb],
        replacement: [0x3ed463b7, 0x3edc9f29, 0x3ef2068c],
    },
    Correction {
        vertex: 63,
        original: [0x3ed4d4cc, 0x3edededb, 0x3efefef8],
        replacement: [0x3f01817c, 0x3f068683, 0x3f13939a],
    },
    Correction {
        vertex: 73,
        original: [0x3e38b8ae, 0x3e40c0ad, 0x3e5cdcca],
        replacement: [0x3ed463b7, 0x3edc9f29, 0x3ef2068c],
    },
    Correction {
        vertex: 74,
        original: [0x3ea2a2a1, 0x3ea8a8b1, 0x3ec2c2bd],
        replacement: [0x3f01817c, 0x3f068683, 0x3f13939a],
    },
    Correction {
        vertex: 75,
        original: [0x3ea2a2a1, 0x3ea8a8b1, 0x3ec2c2bd],
        replacement: [0x3f01817c, 0x3f068683, 0x3f13939a],
    },
    Correction {
        vertex: 85,
        original: [0x3e38b8ad, 0x3e40c0ad, 0x3e5cdccb],
        replacement: [0x3ed463b7, 0x3edc9f29, 0x3ef2068c],
    },
    Correction {
        vertex: 106,
        original: [0x3e38b8ae, 0x3e40c0ad, 0x3e5cdcca],
        replacement: [0x3f147ae1, 0x3f147ae1, 0x3f147ae1],
    },
    Correction {
        vertex: 107,
        original: [0x3e38b8ae, 0x3e40c0ad, 0x3e5cdcca],
        replacement: [0x3f119190, 0x3f13e5cd, 0x3f147ae1],
    },
    Correction {
        vertex: 108,
        original: [0x3ed2d2dd, 0x3edcdcec, 0x3efcfd09],
        replacement: [0x3f7afaf8, 0x3f7efef8, 0x3f800000],
    },
    Correction {
        vertex: 164,
        original: [0x3e38b8ae, 0x3e40c0ad, 0x3e5cdcca],
        replacement: [0x3f147ae1, 0x3f147ae1, 0x3f147ae1],
    },
    Correction {
        vertex: 165,
        original: [0x3ed2d2dd, 0x3edcdcec, 0x3efcfd09],
        replacement: [0x3f7afaf8, 0x3f7efef8, 0x3f800000],
    },
    Correction {
        vertex: 166,
        original: [0x3ed2d2dd, 0x3edcdcec, 0x3efcfd09],
        replacement: [0x3f800000, 0x3f800000, 0x3f800000],
    },
    Correction {
        vertex: 167,
        original: [0x3e38b8ae, 0x3e40c0ad, 0x3e5cdcca],
        replacement: [0x3ed463b7, 0x3edc9f29, 0x3ef2068c],
    },
    Correction {
        vertex: 168,
        original: [0x3e38b8ad, 0x3e40c0ad, 0x3e5cdccb],
        replacement: [0x3ed463b7, 0x3edc9f29, 0x3ef2068c],
    },
    Correction {
        vertex: 169,
        original: [0x3ed4d4cc, 0x3edededb, 0x3efefef8],
        replacement: [0x3f01817c, 0x3f068683, 0x3f13939a],
    },
    Correction {
        vertex: 242,
        original: [0x3e38b8ae, 0x3e40c0ad, 0x3e5cdcca],
        replacement: [0x3ed463b7, 0x3edc9f29, 0x3ef2068c],
    },
    Correction {
        vertex: 243,
        original: [0x3e38b8ae, 0x3e40c0ad, 0x3e5cdcca],
        replacement: [0x3ed463b7, 0x3edc9f29, 0x3ef2068c],
    },
    Correction {
        vertex: 244,
        original: [0x3ea2a2a1, 0x3ea8a8b1, 0x3ec2c2bd],
        replacement: [0x3f01817c, 0x3f068683, 0x3f13939a],
    },
];

/// Returns corrected room geometry only when the entire position and RGB stream matches the built-in geometry.
/// The caller must first identify the built-in ROOM asset and its room shader. Alpha and other attributes stay intact.
pub(crate) fn corrected_room_vertices(
    geometry_index: usize,
    vertex_bytes: &[u8],
    mask: u32,
    stride: usize,
) -> Option<Vec<u8>> {
    if mask != ROOM_MASK || stride != ROOM_STRIDE {
        return None;
    }
    let (count, fingerprint, corrections) = match geometry_index {
        2 => (143, 0x4f611d65b2ebb8de, GEOMETRY_2),
        4 => (162, 0xb07acf3cb0618ce3, GEOMETRY_4),
        6 => (202, 0xb486b179ffb29498, GEOMETRY_6),
        7 => (315, 0x237722c62fbcbdfd, GEOMETRY_7),
        26 => (40, 0x00ddde56602236fd, GEOMETRY_26),
        33 => (78, 0x3e0ddb000a122485, GEOMETRY_33),
        35 => (278, 0xff0253276fa7443e, GEOMETRY_35),
        _ => return None,
    };
    apply_corrections(vertex_bytes, count, fingerprint, corrections)
}

// Hash positions and RGB in vertex order. Alpha is deliberately excluded and is never rewritten.
fn geometry_fingerprint(vertices: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for vertex in vertices.as_chunks::<ROOM_STRIDE>().0 {
        for &byte in vertex[..12].iter().chain(&vertex[COLOR_OFFSET..COLOR_OFFSET + 12]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    hash
}

fn apply_corrections(vertices: &[u8], count: usize, fingerprint: u64, corrections: &[Correction]) -> Option<Vec<u8>> {
    if count.checked_mul(ROOM_STRIDE)? != vertices.len() || geometry_fingerprint(vertices) != fingerprint {
        return None;
    }
    for correction in corrections {
        let offset = correction.vertex.checked_mul(ROOM_STRIDE)?.checked_add(COLOR_OFFSET)?;
        let color = vertices.get(offset..offset.checked_add(12)?)?;
        for (channel, expected) in color.as_chunks::<4>().0.iter().zip(correction.original) {
            if *channel != expected.to_le_bytes() {
                return None;
            }
        }
    }
    let mut result = vertices.to_vec();
    for correction in corrections {
        let offset = correction.vertex * ROOM_STRIDE + COLOR_OFFSET;
        for (channel, replacement) in
            result[offset..offset + 12].as_chunks_mut::<4>().0.iter_mut().zip(correction.replacement)
        {
            channel.copy_from_slice(&replacement.to_le_bytes());
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correction_preserves_alpha_and_other_attributes() {
        let mut vertices = vec![0x27; ROOM_STRIDE * 2];
        let offset = ROOM_STRIDE + COLOR_OFFSET;
        vertices[offset..offset + 12].copy_from_slice(&[0; 12]);
        let corrections = [Correction { vertex: 1, original: [0; 3], replacement: [1, 2, 3] }];
        let corrected = apply_corrections(&vertices, 2, geometry_fingerprint(&vertices), &corrections).unwrap();
        let mut expected = vertices.clone();
        for (channel, value) in expected[offset..offset + 12].as_chunks_mut::<4>().0.iter_mut().zip([1u32, 2, 3]) {
            channel.copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(corrected, expected);
    }

    #[test]
    fn rejects_mismatches_and_out_of_bounds_rows() {
        let vertices = vec![0; ROOM_STRIDE * 2];
        let fingerprint = geometry_fingerprint(&vertices);
        let valid = Correction { vertex: 0, original: [0; 3], replacement: [1; 3] };
        let wrong_rgb = Correction { vertex: 1, original: [1; 3], replacement: [2; 3] };
        let out_of_bounds = Correction { vertex: 2, original: [0; 3], replacement: [2; 3] };
        assert!(apply_corrections(&vertices, 2, fingerprint, &[valid, wrong_rgb]).is_none());
        assert!(apply_corrections(&vertices, 2, fingerprint, &[out_of_bounds]).is_none());
        assert!(apply_corrections(&vertices, 1, fingerprint, &[]).is_none());
        assert!(apply_corrections(&vertices[..vertices.len() - 1], 2, fingerprint, &[]).is_none());
        assert!(apply_corrections(&vertices, usize::MAX, fingerprint, &[]).is_none());
        let mut changed = vertices.clone();
        changed[0] = 1;
        assert!(apply_corrections(&changed, 2, fingerprint, &[]).is_none());
        assert!(corrected_room_vertices(2, &vertices, ROOM_MASK, 0).is_none());
        assert!(corrected_room_vertices(2, &vertices, 0, ROOM_STRIDE).is_none());
        assert!(corrected_room_vertices(usize::MAX, &vertices, ROOM_MASK, ROOM_STRIDE).is_none());
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn room_shadows_clear_every_painted_furniture_shadow_of_the_imported_room() {
        crate::tests::with_prepared_scene(false, |assets, _| {
            let room = assets.assets.iter().find(|asset| asset.is_base() && asset.name == "ROOM").unwrap();
            for index in [2, 4, 6, 7, 26, 33, 35] {
                let geometry = &room.model.geometries[index];
                let stride = geometry.stride as usize;
                let corrected =
                    crate::baked_shadows::corrected_room_vertices(index, &geometry.vertex_bytes, geometry.mask, stride);
                assert!(corrected.is_some(), "{} keeps its painted shadow", geometry.name);
            }
        });
    }
}
