//! `openosaka debug mcp` over stdio, with no content: the handshake, the tool list, a refusal when no world can start, and
//! that stdout carries nothing but JSON-RPC. The runs that start a world are in `content::mcp`.
#![cfg(feature = "debug")]
use std::time::Duration;

use serde_json::json;

use crate::support::mcp::{Scratch, Server};

#[test]
fn the_server_handshakes_lists_its_tools_and_keeps_stdout_to_the_protocol() {
    let scratch = Scratch::new("handshake");
    let mut server = Server::start(&scratch.settings(), None);
    let init = server.initialize();
    assert_eq!(init["serverInfo"]["name"], "openosaka");
    assert!(init["capabilities"]["tools"].is_object(), "{init}");

    let tools = server.request("tools/list", json!({}));
    let names: Vec<&str> =
        tools["tools"].as_array().expect("tool list").iter().filter_map(|tool| tool["name"].as_str()).collect();
    for expected in [
        "world_start",
        "world_replay",
        "world_step",
        "world_state",
        "events_drain",
        "force_action",
        "force_script",
        "explain_choices",
        "play_animation",
        "walk_to",
        "set_autonomy",
        "set_actor",
        "set_time",
        "set_simulation",
        "item_grant",
        "item_revoke",
        "item_wear",
        "shop_offer",
        "shop_expire",
        "shop_buy",
        "trigger_ending",
        "list_actions",
        "list_animations",
        "list_items",
        "list_faces",
        "set_face",
        "config_get",
        "config_set",
        "frame_capture",
    ] {
        assert!(names.contains(&expected), "tool {expected} is missing from {names:?}");
    }
    let start = tools["tools"]
        .as_array()
        .and_then(|tools| tools.iter().find(|tool| tool["name"] == "world_start"))
        .expect("world_start");
    assert!(start["inputSchema"]["properties"]["seed"].is_object(), "the parameters carry a JSON schema: {start}");

    // The static listings need no world.
    let actions = server.json("list_actions", json!({}));
    assert!(
        actions.as_array().expect("actions").iter().any(|action| action["name"] == "walk" && action["kind"] == "walk")
    );
    let clips = server.json("list_animations", json!({}));
    assert!(clips.as_array().expect("clips").iter().all(|clip| clip["kind"] == "clip" || clip["kind"] == "wrapper"));
    assert!(
        server
            .json("list_items", json!({}))
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["key"] == "ending" && item["ending"] == true)
    );

    // Without a world, or without content, a call is a readable tool error, not a protocol failure.
    let (refused, content) = server.tool("world_state", json!({}));
    assert!(refused && content[0]["text"].as_str().is_some_and(|text| text.contains("world_start")), "{content:?}");
    let (refused, content) = server.tool("world_start", json!({ "seed": 1 }));
    assert!(refused && content[0]["text"].as_str().is_some_and(|text| text.contains("content")), "{content:?}");
    let config = server.json("config_get", json!({}));
    assert!(config["content_error"].is_string(), "{config}");
    // A misspelled field is refused by name, whether the tool has parameters or none.
    for tool in ["set_time", "world_state"] {
        let answer = server.answer(tool, json!({ "seconds": 1 })).to_string();
        assert!(answer.contains("unknown field `seconds`"), "{tool}: {answer}");
    }
    server.finish();
}

#[test]
fn waiting_for_a_running_server_has_a_deadline() {
    let scratch = Scratch::new("shutdown-deadline");
    let mut server = Server::start(&scratch.settings(), None);
    server.initialize();
    assert!(server.wait_for_exit(Duration::ZERO).is_none());
    server.finish();
}

#[test]
fn help_says_how_to_register_the_server() {
    let scratch = crate::support::Scratch::new("mcp-help").unwrap();
    let output = scratch.command().args(["debug", "mcp", "--help"]).output().expect("run openosaka debug mcp --help");
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).expect("UTF-8 help");
    assert!(
        help.contains("mcpServers")
            && help.contains("\"command\"")
            && help.contains("\"mcp\"")
            && help.contains("openosaka debug tools"),
        "{help}"
    );
}
