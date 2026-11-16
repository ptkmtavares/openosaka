//! Clip cursors under controller blends, from synthetic clips only.
/// A controller blend advances both clips by 0 every update. A clip started on `last` (what the original pushes for the
/// second `lightSaber02` and `punchingBag03`) holds its final frame through it. `continue` as the only token is a
/// duration of 0 (`atof`), and such a clip toggled between the cursors -1 and 0 every update: the pose alternated.
#[test]
fn a_clip_started_on_last_holds_its_final_frame_through_blend_updates() {
    use openosaka_sim::action::Token;
    use openosaka_sim::controller::Clip;

    let cursors = |token: &str| {
        let mut clip = Clip::new(250.0);
        clip.set_params(&[Token::copy_of(token).unwrap()]);
        (0..4)
            .map(|_| {
                clip.advance(0.0);
                clip.cursor()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(cursors("last"), [249.0; 4]);
    assert_eq!(cursors("continue"), [-1.0, 0.0, -1.0, 0.0]);
}
