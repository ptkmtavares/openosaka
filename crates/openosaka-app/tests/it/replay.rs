//! `openosaka debug replay` refuses a journal of another format before it reaches the content. The replays that rebuild a
//! recorded session are in `content::replay`.
#![cfg(feature = "debug")]
use crate::support::{Scratch, stderr};

#[test]
fn a_journal_of_another_format_is_refused() {
    let scratch = Scratch::new("format").unwrap();
    let session = scratch.join("session");
    std::fs::create_dir_all(&session).unwrap();
    for format in [1, 99] {
        std::fs::write(session.join("header.json"), format!(r#"{{"format":{format}}}"#)).unwrap();
        let output = scratch.command().args(["debug", "replay"]).arg(&session).output().unwrap();
        let error = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{error}");
        assert!(error.contains(&format!("journal format {format} is not supported")), "{error}");
    }
}
