//! `openosaka debug replay` refuses a journal of another format before it reaches the content. The replays that rebuild a
//! recorded session are in `content::replay`.
#![cfg(feature = "debug")]
use crate::support::{Scratch, stderr};

#[test]
fn a_journal_of_another_format_is_refused() {
    let scratch = Scratch::new("format").unwrap();
    let session = scratch.join("session");
    std::fs::create_dir_all(&session).unwrap();
    std::fs::write(session.join("header.json"), br#"{"format": 99}"#).unwrap();
    std::fs::write(session.join("journal.jsonl"), b"").unwrap();
    let output = scratch.command().args(["debug", "replay"]).arg(&session).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("journal format 99 is not supported by this build (expects 1)"),
        "{}",
        stderr(&output)
    );
}
