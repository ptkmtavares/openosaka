use openosaka_import::{GameSource, import_game};
use openosaka_testkit::Scratch;

#[test]
fn import_rejects_content_inside_the_game_directory() {
    let root = Scratch::new("game-guard");
    let game = root.join("game");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(game.join("tsu_han.exe"), b"exe").unwrap();
    let source = GameSource::open(&game).unwrap();
    for content in [game.clone(), game.join("content"), game.join("a/b/c")] {
        let err = import_game(&source, &content).err().expect("must be rejected");
        assert!(matches!(err, openosaka_import::ImportError::Contract(_)), "{err}");
    }
    // Nothing was created inside the (fake) original: only its executable is there.
    assert_eq!(std::fs::read_dir(&game).unwrap().count(), 1);
    #[cfg(unix)]
    {
        let link = root.join("link");
        std::os::unix::fs::symlink(&game, &link).unwrap();
        assert!(import_game(&source, &link.join("content")).is_err());
        assert_eq!(std::fs::read_dir(&game).unwrap().count(), 1);
    }
}
