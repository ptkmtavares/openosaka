//! Imported animations against the original game.
use crate::support::base_content;
use openosaka_content::ContentStore;
use openosaka_content::anim::TargetKind;
use openosaka_core::curve::CachedCurve;
use openosaka_import::original::hga::{Hga, parse_hga};
use openosaka_import::source::catalog::PACKS;
use openosaka_import::source::{SourcePacks, cached_curve};
use openosaka_testkit::original;
use std::collections::HashMap;
use std::sync::LazyLock;

static SOURCE: LazyLock<SourcePacks> = LazyLock::new(|| {
    let files: Vec<&str> = PACKS.iter().filter(|p| p.file.starts_with("animation/")).map(|p| p.file).collect();
    SourcePacks::load(&original(), &files).expect("load animation packs")
});

static ANIM_SOURCE: LazyLock<Vec<(String, Hga<'static>)>> = LazyLock::new(|| {
    PACKS
        .iter()
        .filter(|p| p.file.starts_with("animation/"))
        .flat_map(|p| p.entries.iter().map(move |e| (p.file, e.name)))
        .map(|(file, name)| {
            let bytes = SOURCE.member(file, name).expect("member");
            let hga = parse_hga(bytes).expect("parse hga");
            (format!("{file}/{name}"), hga)
        })
        .collect()
});

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn all_185_anim_groups_match_hga_period_and_segments_bit_for_bit() {
    let store = ContentStore::open(&base_content()).expect("open base content");
    let listed = store.list_prefix("anims/");
    assert_eq!(listed.len(), 185, "expected 185 animation groups");

    let mut checked_groups = 0usize;
    let mut checked_tracks = 0usize;

    for (member_label, hga) in ANIM_SOURCE.iter() {
        let mut control_by_name = HashMap::with_capacity(hga.controls.len());
        for (i, c) in hga.controls.iter().enumerate() {
            control_by_name.entry(c.name).or_insert(i);
        }
        let mut curve_by_name = HashMap::with_capacity(hga.curves.len());
        for (i, c) in hga.curves.iter().enumerate() {
            curve_by_name.entry(c.name).or_insert(i);
        }

        for group in &hga.groups {
            let clip = store.load_anim(group.name).unwrap_or_else(|e| panic!("{member_label}/{}: {e}", group.name));
            assert_eq!(clip.name, group.name);
            assert_eq!(clip.tracks.len(), group.control_names.len(), "{member_label}/{}: track count", group.name);

            let mut expected_period: Option<f32> = None;
            for (track, &control_name) in clip.tracks.iter().zip(&group.control_names) {
                let control = &hga.controls[control_by_name[control_name]];
                let curve = &hga.curves[curve_by_name[control.curve]];

                let total = curve.segments.iter().fold(0.0f32, |acc, s| acc + s.duration);
                expected_period.get_or_insert(total);

                assert_eq!(track.target, control.target);
                assert_eq!(track.target_type, control.target_type);
                assert_eq!(track.component, control.component);
                assert_eq!(track.curve_name, control.curve);
                assert_eq!(track.mode, curve.mode);

                let expected_kind = match (control.target_type, control.component) {
                    (4 | 11, 0..=8 | 13) => TargetKind::Node,
                    (3, 14..=19) => TargetKind::Texture,
                    (1, 20) => TargetKind::Material,
                    other => panic!("unexpected pair {other:?}"),
                };
                assert_eq!(track.target_kind, expected_kind);

                assert_eq!(track.segments.len(), curve.segments.len());
                for (got_seg, want_seg) in track.segments.iter().zip(&curve.segments) {
                    assert_eq!(got_seg.duration.to_bits(), want_seg.duration.to_bits());
                    assert_eq!(got_seg.delta.to_bits(), want_seg.delta.to_bits());
                    assert_eq!(got_seg.base.to_bits(), want_seg.base.to_bits());
                }

                let want_cached = cached_curve(curve).expect("want cached curve");
                let got_cached = CachedCurve::from_segments(
                    &track.curve_name,
                    track.segments.iter().map(|s| (s.duration, s.delta, s.base)),
                )
                .expect("got cached curve");

                for step in 0..100 {
                    let t = clip.period * (step as f32 / 99.0);
                    let got_val = got_cached.sample(t).expect("sample got");
                    let want_val = want_cached.sample(t).expect("sample want");
                    assert_eq!(
                        got_val.to_bits(),
                        want_val.to_bits(),
                        "{member_label}/{}/{} at step {step} (t={t})",
                        group.name,
                        control_name
                    );
                }

                checked_tracks += 1;
            }

            assert_eq!(
                clip.period.to_bits(),
                expected_period.unwrap().to_bits(),
                "{member_label}/{}: period bits",
                group.name
            );
            checked_groups += 1;
        }
    }

    assert_eq!(checked_groups, 185);
    assert!(checked_tracks > 0);
}
