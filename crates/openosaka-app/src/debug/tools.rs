//! The tools of the debug suite by name: [`request`] builds a tool call (a name and its JSON arguments) into the
//! [`Request`] the world thread answers, and [`list`] prints the tools with their parameter schemas. The names,
//! descriptions and schemas are the MCP server's, so `debug tools`, `debug run` and `debug mcp` cannot drift apart.
use std::error::Error;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use openosaka_runtime::session::{Command, PokeTarget};

use super::{
    engine::Request,
    mcp,
    params::{self, MenuCall, PointerKind},
};

/// What an unknown tool name is answered with; the rest of the message lists the tools.
const UNKNOWN_TOOL: &str = "unknown tool";

/// Builds the call of `tool` with `args` (an object; `null` means no arguments) into a request, the same way the MCP
/// server builds it from its tool call.
pub(super) fn request(tool: &str, args: Value) -> Result<Request, String> {
    let args = if args.is_null() { Value::Object(Map::new()) } else { args };
    Ok(match tool {
        "world_start" => arguments::<params::WorldStart>(tool, args)?.into_request(),
        "world_replay" => arguments::<params::WorldReplay>(tool, args)?.into_request()?,
        "world_stop" => arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::Stop)?,
        "world_step" => arguments::<params::WorldStep>(tool, args)?.into_request(),
        "world_state" => arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::State)?,
        "events_drain" => arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::Drain)?,
        "list_actions" => {
            arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| params::list_actions())?
        }
        "list_animations" => {
            arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| params::list_animations())?
        }
        "list_items" => arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| params::list_items())?,
        "list_faces" => arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| params::list_faces())?,
        "set_face" => arguments::<params::SetFace>(tool, args)?.into_request(),
        "config_get" => arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::ConfigGet)?,
        "config_set" => arguments::<params::ConfigSet>(tool, args)?.into_request(),
        "force_action" => arguments::<params::ForceAction>(tool, args)?.into_request(),
        "force_script" => arguments::<params::ForceScript>(tool, args)?.into_request(),
        "explain_choices" => arguments::<params::ExplainChoices>(tool, args)?.into_request(),
        "play_animation" => arguments::<params::PlayAnimation>(tool, args)?.into_request(),
        "walk_to" => arguments::<params::WalkTo>(tool, args)?.into_request(),
        "set_autonomy" => arguments::<params::SetAutonomy>(tool, args)?.into_request(),
        "set_actor" => arguments::<params::SetActor>(tool, args)?.into_request(),
        "set_time" => arguments::<params::SetTime>(tool, args)?.into_request(),
        "set_simulation" => arguments::<params::SetSimulation>(tool, args)?.into_request(),
        "item_grant" => arguments::<params::ItemKey>(tool, args)?.into_request(Command::GrantItem),
        "item_revoke" => arguments::<params::ItemKey>(tool, args)?.into_request(Command::RevokeItem),
        "item_wear" => arguments::<params::ItemKey>(tool, args)?.into_request(Command::WearItem),
        "shop_offer" => arguments::<params::ItemKey>(tool, args)?.into_request(Command::ForceOffer),
        "shop_expire" => {
            arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| params::just(Command::ExpireOffer))?
        }
        "shop_buy" => {
            arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| params::just(Command::BuyOffer))?
        }
        "shop_click" => arguments::<params::ShopClick>(tool, args)?.into_request(),
        "poke" => arguments::<params::NoParams>(tool, args)
            .map(|params::NoParams {}| params::just(Command::Poke(PokeTarget::Actor)))?,
        "trigger_ending" => {
            arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| params::just(Command::TriggerEnding))?
        }
        "frame_capture" => arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::Capture)?,
        "render_tune" => arguments::<params::RenderTune>(tool, args)?.into_request(),
        "shadow_stats" => arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::ShadowStats)?,
        "shadow_map" => Request::ShadowMap(arguments::<params::ShadowMapParams>(tool, args)?.map),
        "menu_open" => arguments::<params::MenuOpen>(tool, args)?.into_request()?,
        "menu_pointer" => {
            let p = arguments::<params::MenuPointer>(tool, args)?;
            Request::Menu(MenuCall::Pointer(p.event.unwrap_or(PointerKind::Move), [p.x, p.y]))
        }
        "menu_click" => {
            let p = arguments::<params::MenuPoint>(tool, args)?;
            Request::Menu(MenuCall::Click([p.x, p.y]))
        }
        "menu_notice" => Request::Menu(MenuCall::Notice(arguments::<params::MenuNotice>(tool, args)?.text)),
        "menu_hit_test" => {
            let p = arguments::<params::MenuPoint>(tool, args)?;
            Request::Menu(MenuCall::HitTest([p.x, p.y]))
        }
        "menu_widgets" => {
            arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::Menu(MenuCall::Widgets))?
        }
        "menu_dump" => {
            arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::Menu(MenuCall::Dump))?
        }
        "menu_frame" => {
            arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::Menu(MenuCall::Frame))?
        }
        "menu_close" => {
            arguments::<params::NoParams>(tool, args).map(|params::NoParams {}| Request::Menu(MenuCall::Close))?
        }
        _ => return Err(unknown_tool(tool)),
    })
}

/// Checks a scenario call without opening a replay bundle until the call executes.
pub(super) fn validate(tool: &str, args: Value) -> Result<(), String> {
    let args = if args.is_null() { Value::Object(Map::new()) } else { args };
    match tool {
        "world_replay" => arguments::<params::WorldReplay>(tool, args).map(|_| ()),
        "world_step" => {
            let params = arguments::<params::WorldStep>(tool, args)?;
            if params.passes > super::engine::MAX_PASSES {
                return Err(format!(
                    "passes {} is above the limit of {} per call",
                    params.passes,
                    super::engine::MAX_PASSES
                ));
            }
            Ok(())
        }
        _ => request(tool, args).map(|_| ()),
    }
}

/// The refusal of a tool name that does not exist, with the names that do (sorted).
fn unknown_tool(tool: &str) -> String {
    let tools = mcp::tools();
    let mut names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    names.sort();
    format!("{UNKNOWN_TOOL} `{tool}`; tools: {}", names.join(", "))
}

/// The arguments of `tool` as its parameter struct.
fn arguments<T: DeserializeOwned>(tool: &str, args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|error| format!("tool `{tool}`: invalid arguments: {error}"))
}

/// `debug tools`: prints every tool with its parameters, as the MCP server lists them. Human output is the name and
/// the first sentence of the description, then one line per parameter ([`parameters`]); `json` prints name,
/// description and input schema of each.
pub(crate) fn list(json: bool) -> Result<(), Box<dyn Error>> {
    let mut tools = mcp::tools();
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    if json {
        let tools: Vec<Value> = tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.input_schema,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&tools)?);
    } else {
        let width = tools.iter().map(|tool| tool.name.len()).max().unwrap_or(0);
        for tool in &tools {
            let description = tool.description.as_deref().unwrap_or("");
            println!("{:width$}  {}", tool.name, first_sentence(description));
            for line in parameters(&tool.input_schema) {
                println!("    {line}");
            }
        }
    }
    Ok(())
}

/// One line per parameter of an input schema: its name, what it takes and whether it is required.
fn parameters(schema: &Map<String, Value>) -> Vec<String> {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else { return Vec::new() };
    let required = schema.get("required").and_then(Value::as_array);
    let definitions = schema.get("$defs");
    properties
        .iter()
        .map(|(name, property)| {
            let needed = required.is_some_and(|names| names.iter().any(|entry| entry == name.as_str()));
            let needed = if needed { "required" } else { "optional" };
            format!("{name}: {}, {needed}", kind(property, definitions))
        })
        .collect()
}

/// What a property takes, from the schema shapes the parameter structs make: a type, the values of an enum joined by
/// `|`, `array of` or `map of` an inner kind. A `null` alternative only says the parameter may be left out.
fn kind(property: &Value, definitions: Option<&Value>) -> String {
    let null = Value::from("null");
    if let Some(name) = property["$ref"].as_str().and_then(|path| path.rsplit('/').next())
        && let Some(definition) = definitions.and_then(|definitions| definitions.get(name))
    {
        return kind(definition, definitions);
    }
    if let Some(any) = property["anyOf"].as_array() {
        let choices: Vec<String> =
            any.iter().filter(|one| one["type"] != null).map(|one| kind(one, definitions)).collect();
        return choices.join("|");
    }
    let values: Vec<&str> = match (property["oneOf"].as_array(), property["enum"].as_array()) {
        (Some(one), _) => one.iter().filter_map(|one| one["const"].as_str()).collect(),
        (None, Some(values)) => values.iter().filter_map(Value::as_str).collect(),
        (None, None) => Vec::new(),
    };
    if !values.is_empty() {
        return values.join("|");
    }
    let name = match &property["type"] {
        Value::Array(types) => types.iter().find(|one| **one != null).and_then(Value::as_str),
        other => other.as_str(),
    };
    match name {
        Some("array") => format!("array of {}", kind(&property["items"], definitions)),
        Some("object") if property["additionalProperties"].is_object() => {
            format!("map of {}", kind(&property["additionalProperties"], definitions))
        }
        other => other.unwrap_or("any").to_owned(),
    }
}

/// The text up to and including the first sentence end (a full stop followed by a space), or all of it.
fn first_sentence(text: &str) -> &str {
    match text.find(". ") {
        Some(end) => &text[..=end],
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{UNKNOWN_TOOL, request};
    use crate::debug::mcp;

    #[test]
    fn every_mcp_tool_is_known_to_the_scenario_dispatcher() {
        let tools = mcp::tools();
        assert!(!tools.is_empty());
        for tool in tools {
            // Empty arguments may be refused (a required field is missing), but never as an unknown tool.
            if let Err(message) = request(&tool.name, json!({})) {
                assert!(!message.starts_with(UNKNOWN_TOOL), "{}: {message}", tool.name);
            }
        }
    }

    #[test]
    fn the_listing_shows_each_parameter_with_its_type_and_values() {
        let tools = mcp::tools();
        let listed = |name: &str| {
            let tool = tools.iter().find(|tool| tool.name == name).unwrap();
            super::parameters(&tool.input_schema)
        };
        for (tool, line) in [
            ("world_start", "seed: integer, required"),
            ("world_start", "profile: string, optional"),
            ("world_start", "canvas: small|medium|big, optional"),
            ("force_action", "timing: now|next, optional"),
            ("force_action", "params: array of string, optional"),
            ("set_time", "clock_seconds: number, optional"),
            ("shadow_map", "map: rigid|moving|occlusion, required"),
            ("render_tune", "values: map of number, optional"),
            ("set_face", "face: integer|string, optional"),
        ] {
            assert!(listed(tool).iter().any(|entry| entry == line), "{tool}: {line}: {:?}", listed(tool));
        }
        assert!(listed("world_state").is_empty());
    }

    #[test]
    fn an_unknown_tool_lists_the_real_ones() {
        let message = request("nope", Value::Null).err().unwrap();
        assert!(message.starts_with("unknown tool `nope`; tools: "), "{message}");
        assert!(message.contains("world_start") && message.contains("frame_capture"), "{message}");
    }

    #[test]
    fn arguments_are_checked_against_the_parameters() {
        assert!(request("world_step", json!({ "passes": 3 })).is_ok());
        assert!(request("world_step", Value::Null).is_err());
        assert!(request("set_time", Value::Null).is_ok());
        assert!(request("world_state", json!({ "passes": 3 })).is_err());
    }

    /// A misspelled field would be a call that answers and does nothing, so every tool names it.
    #[test]
    fn every_tool_refuses_a_field_it_does_not_have() {
        for tool in mcp::tools() {
            let message = request(&tool.name, json!({ "seconds": 1 })).err().unwrap_or_default();
            assert!(message.contains("unknown field `seconds`"), "{}: {message}", tool.name);
        }
    }
}
