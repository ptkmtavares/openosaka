//! `openosaka debug mcp` on the imported content: a world starts, steps, takes a forced action and reports it; a frame is
//! captured; every shop offer renders.
#![cfg(feature = "debug")]
#[cfg(feature = "window")]
use serde_json::Value;
use serde_json::json;

use crate::support::mcp::started;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_world_starts_steps_takes_a_forced_action_and_reports_it() {
    let (_scratch, mut server) = started("round-trip", 7, 600);

    let money = 12_345;
    server.json("set_autonomy", json!({ "enabled": false }));
    let baseline = server.json("world_step", json!({ "passes": 1 }));
    let initial_hair = baseline["state"]["reach"]["hair"].as_f64().expect("initial hair reach");
    server.json("set_actor", json!({ "money": money, "need_50": 1.5 }));
    server.json("play_animation", json!({ "clip": "sleep", "duration_ms": 3000 }));
    let after = server.json("world_step", json!({ "passes": 5 }));
    assert_eq!(after["state"]["action"], "sleep", "{after}");
    assert!(
        after["events"]
            .as_array()
            .expect("events")
            .iter()
            .any(|event| event["kind"] == "action_started" && event["detail"] == "sleep")
    );
    // The forced relocation leaves her dress and hair on her; the initial reach gives hair a scale-independent bound.
    let reach = &after["state"]["reach"];
    assert!(
        reach["cloth"].as_f64().is_some_and(|cloth| cloth < 100.0)
            && reach["hair"].as_f64().is_some_and(|hair| initial_hair > 0.0 && hair < initial_hair * 3.0),
        "{reach}"
    );
    let state = server.json("world_state", json!({}));
    assert_eq!((state["money"].as_u64(), state["autonomous"].as_bool()), (Some(money), Some(false)));
    assert_eq!(state["needs"]["need_50"], 1.5);
    // The physics summary: the garment pieces, the body deviation and (while `secondary_physics` is on, its default) the counters.
    assert!(!state["physics"]["secondary"].is_null(), "on by default: {}", state["physics"]);
    server.json("config_set", json!({ "secondary_physics": false }));
    let off = server.json("world_state", json!({}));
    assert!(off["physics"]["secondary"].is_null(), "off when switched off: {}", off["physics"]);
    server.json("config_set", json!({ "secondary_physics": true }));
    server.json("world_step", json!({ "passes": 5 }));
    let state = server.json("world_state", json!({}));
    let physics = &state["physics"];
    assert!(
        physics["cloth"].as_array().is_some_and(|pieces| !pieces.is_empty() && pieces[0]["loose"].as_u64() > Some(0))
    );
    assert!(physics["body_deviation"]["max"].is_number(), "{physics}");
    assert!(
        physics["secondary"]["pushed"].is_number() && physics["secondary"]["mean_microseconds"].is_number(),
        "{physics}"
    );

    // A wrong name is refused with the valid ones, and the world carries on.
    let (refused, content) = server.tool("force_action", json!({ "action": "dance" }));
    let text = content[0]["text"].as_str().expect("text");
    assert!(refused && text.contains("unknown action") && text.contains("walk"), "{text}");
    assert_eq!(server.json("world_state", json!({}))["action"], "sleep");

    // A second world_start replaces the first.
    let again = server.json("world_start", json!({ "seed": 7, "canvas": "small" }));
    assert_eq!(again["state"]["updates"], 0);
    assert_eq!(again["state"]["options"]["canvas"], "small");
    server.finish();
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn automatic_camera_option_round_trips_through_mcp() {
    let (_scratch, mut server) = started("camera-option", 7, 0);
    for enabled in [false, true] {
        server.json("config_set", json!({ "automatic_camera": enabled }));
        server.json("world_step", json!({ "passes": 1 }));
        assert_eq!(server.json("world_state", json!({}))["options"]["automatic_camera"], enabled);
        assert_eq!(server.json("config_get", json!({}))["options"]["automatic_camera"], enabled);
    }
    server.finish();
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn config_set_refuses_sound_without_applying_other_options() {
    let (_scratch, mut server) = started("config-atomic", 7, 0);
    let before = server.json("world_state", json!({}))["options"].clone();
    let current = before["smooth_transitions"].as_bool().expect("smooth transitions option");

    for sound in [false, true] {
        let (refused, _) = server.tool("config_set", json!({ "smooth_transitions": !current, "sound": sound }));
        assert!(refused, "sound={sound} must be refused");
        server.json("world_step", json!({ "passes": 1 }));
        assert_eq!(server.json("world_state", json!({}))["options"], before, "sound={sound}");
    }

    server.json("config_set", json!({ "smooth_transitions": !current }));
    server.json("world_step", json!({ "passes": 1 }));
    assert_eq!(server.json("world_state", json!({}))["options"]["smooth_transitions"], !current);
    server.finish();
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn stop_reports_profile_publication() {
    use std::fs;

    use crate::support::mcp::{Scratch, Server};

    let scratch = Scratch::new("stop-publication");
    let profile = openosaka_testkit::Scratch::new("mcp-stop-profile");
    let mut server = Server::start(&scratch.settings(), Some(&openosaka_testkit::content()));
    server.initialize();
    server.json("world_start", json!({ "seed": 7, "profile": profile.as_ref() }));
    server.json("set_actor", json!({ "money": 12345 }));
    server.json("world_step", json!({ "passes": 1 }));
    assert_eq!(server.json("world_stop", json!({}))["stopped"], true);
    let restarted = server.json("world_start", json!({ "seed": 7, "profile": profile.as_ref() }));
    assert_eq!(restarted["state"]["money"], 12345);

    let primary = profile.join("default/save.openosaka");
    fs::rename(&primary, profile.join("saved-copy")).expect("move primary aside");
    fs::create_dir(&primary).expect("block publication");
    let (failed, content) = server.tool("world_stop", json!({}));
    let text = content[0]["text"].as_str().expect("error text");
    assert!(failed && text.contains("final save"), "{text}");
    server.finish();
}

#[test]
#[cfg(unix)]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn failed_replacements_keep_the_running_world() {
    use std::{fs, os::unix::fs::symlink};

    use crate::support::mcp::{Scratch, Server};

    let scratch = Scratch::new("replacement-failure");
    let content = openosaka_testkit::Scratch::new("mcp-replacement-content");
    let base = content.join("base");
    let source = openosaka_testkit::content().join("base");
    symlink(&source, &base).expect("link imported base");
    let mut server = Server::start(&scratch.settings(), Some(content.as_ref()));
    server.initialize();
    server.json("world_start", json!({ "seed": 7 }));
    server.json("set_autonomy", json!({ "enabled": false }));
    server.json("set_actor", json!({ "money": 12345 }));
    server.json("world_step", json!({ "passes": 5 }));

    let (refused, _) = server.tool("world_start", json!({ "seed": 8, "start_time": -5 }));
    assert!(refused, "invalid start time must be refused");
    let state = server.json("world_state", json!({}));
    assert_eq!(state["money"], 12345);
    assert_eq!(state["updates"], 5);

    fs::remove_file(&base).expect("remove scratch link");
    let (refused, _) = server.tool("world_start", json!({ "seed": 8 }));
    assert!(refused, "missing content must be refused");
    let stepped = server.json("world_step", json!({ "passes": 1 }));
    assert_eq!(stepped["state"]["money"], 12345);
    assert_eq!(stepped["state"]["updates"], 6);

    symlink(&source, &base).expect("restore scratch link");
    let replacement = server.json("world_start", json!({ "seed": 8 }));
    assert_eq!(replacement["state"]["updates"], 0);
    server.finish();
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
#[cfg(feature = "window")]
fn a_frame_is_captured_as_a_png_of_the_canvas() {
    let (_scratch, mut server) = started("capture", 7, 600);
    let (refused, blocks) = server.tool("frame_capture", json!({}));
    assert!(!refused, "{blocks:?}");
    let image = blocks.iter().find(|block| block["type"] == "image").expect("an image block");
    assert_eq!(image["mimeType"], "image/png");
    let info: Value = serde_json::from_str(blocks.iter().find_map(|block| block["text"].as_str()).expect("info text"))
        .expect("info JSON");
    assert_eq!((info["width"].as_u64(), info["height"].as_u64()), (Some(800), Some(600)));
    assert!(image["data"].as_str().is_some_and(|data| data.starts_with("iVBORw0KGgo")), "PNG signature in base64");
    server.finish();
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
#[cfg(feature = "window")]
fn every_shop_offer_renders() {
    let (_scratch, mut server) = started("shop-items", 1, 40);
    let items = server.json("list_items", json!({}));
    let keys: Vec<String> =
        items.as_array().expect("items").iter().map(|item| item["key"].as_str().expect("key").to_owned()).collect();
    // The overlay skin draws (bodyBlade's pieces, nenekoCap's cap) carry the overlay projection, not the camera's.
    assert!(keys.iter().any(|key| key == "nenekoCap"));
    assert!(keys.iter().any(|key| key == "bodyBlade"));
    for key in &keys {
        server.json("shop_offer", json!({ "key": key }));
        server.json("world_step", json!({ "passes": 3 }));
        let (refused, blocks) = server.tool("frame_capture", json!({}));
        let text = blocks.iter().find_map(|block| block["text"].as_str()).unwrap_or_default();
        assert!(!refused, "the shop offer {key} does not render: {text}");
    }
    server.finish();
}
