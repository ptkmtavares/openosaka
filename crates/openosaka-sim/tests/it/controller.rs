//! Clip cursors under controller blends, from synthetic clips only.
/// A zero-duration blend holds `last` on the final frame. A lone `continue` token is parsed as
/// duration zero; this synthetic clip alternates between cursors -1 and 0 on zero-delta updates.
#[test]
fn last_holds_the_final_frame_and_zero_duration_continue_alternates() {
    use openosaka_sim::action::Token;
    use openosaka_sim::controller::Clip;

    let cursors = |token: &str| {
        let mut clip = Clip::new(250.0);
        clip.set_params(&[Token::copy_of(token).unwrap()]).unwrap();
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
