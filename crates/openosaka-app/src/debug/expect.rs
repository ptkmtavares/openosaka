//! What a scenario line expects of its call: `expect` of the state the call answers, `expect_event` of the events it
//! reports.
use serde_json::Value;

/// The tools whose answer holds events.
const EVENT_TOOLS: [&str; 2] = ["world_step", "events_drain"];

/// The tools that answer a list, so their `expect` is a list of elements and not an object of fields.
const LIST_TOOLS: [&str; 4] = ["events_drain", "list_actions", "list_animations", "list_items"];

/// Longest quoted value in a failure message.
const QUOTED: usize = 160;

/// Most events a failure message lists.
const LISTED_EVENTS: usize = 8;

/// The expectations of one scenario line.
#[derive(Default)]
pub(super) struct Expect {
    state: Option<Value>,
    event: Option<Value>,
}

impl Expect {
    /// The expectations of a call of `tool`; refuses one that the tool could never meet.
    pub(super) fn new(tool: &str, state: Option<Value>, event: Option<Value>) -> Result<Self, String> {
        if let Some(expected) = &state {
            if LIST_TOOLS.contains(&tool) {
                if !expected.is_array() {
                    return Err(format!("`expect` of `{tool}` must be a list of elements its answer holds"));
                }
            } else if !expected.is_object() {
                return Err("`expect` must be an object of the fields to compare".to_owned());
            }
        }
        if event.as_ref().is_some_and(|event| !event.is_object()) {
            return Err("`expect_event` must be an object of the fields to compare".to_owned());
        }
        if event.is_some() && !EVENT_TOOLS.contains(&tool) {
            return Err(format!("`expect_event` needs a call that reports events: {}", EVENT_TOOLS.join(" or ")));
        }
        Ok(Self { state, event })
    }

    /// Whether the line expects nothing.
    #[cfg(feature = "window")]
    pub(super) fn is_empty(&self) -> bool {
        self.state.is_none() && self.event.is_none()
    }

    /// Compares `answer`, the result of the call, with the expectations. The state is the answer's `state` when it has
    /// one (`world_start`, `world_step` and the commands), else the whole answer (`world_state` and the lists).
    ///
    /// # Errors
    /// The first difference, naming the field, what was expected and what the answer holds.
    pub(super) fn check(&self, answer: &Value) -> Result<(), String> {
        if let Some(expected) = &self.state {
            let actual = answer.get("state").unwrap_or(answer);
            let path = if actual.is_array() { "answer" } else { "state" };
            if let Some(difference) = difference(expected, actual, path) {
                return Err(format!("expectation failed: {difference}"));
            }
        }
        if let Some(expected) = &self.event {
            let events = answer.get("events").unwrap_or(answer).as_array().map_or(&[][..], Vec::as_slice);
            if !events.iter().any(|event| difference(expected, event, "event").is_none()) {
                return Err(format!(
                    "expectation failed: no event matches {}; {}",
                    quoted(expected),
                    reported(events, expected.get("kind"))
                ));
            }
        }
        Ok(())
    }
}

/// Where `actual` does not satisfy `expected`: an object needs every expected field, an array every expected element
/// in any order (an empty one needs an empty array), a scalar the same value.
fn difference(expected: &Value, actual: &Value, path: &str) -> Option<String> {
    match (expected, actual) {
        (Value::Object(expected), Value::Object(actual)) => expected.iter().find_map(|(key, value)| {
            let path = format!("{path}.{key}");
            match actual.get(key) {
                Some(found) => difference(value, found, &path),
                None => Some(format!(
                    "{path} is not in the answer, which has: {}",
                    actual.keys().map(String::as_str).collect::<Vec<_>>().join(", ")
                )),
            }
        }),
        (Value::Array(wanted), Value::Array(found)) if wanted.is_empty() => {
            (!found.is_empty()).then(|| format!("{path}: expected nothing, got {}", quoted(actual)))
        }
        (Value::Array(wanted), Value::Array(found)) => wanted
            .iter()
            .find(|wanted| !found.iter().any(|one| difference(wanted, one, path).is_none()))
            .map(|missing| format!("{path}: expected it to hold {}, got {}", quoted(missing), quoted(actual))),
        _ if same(expected, actual) => None,
        _ => Some(format!("{path}: expected {}, got {}", quoted(expected), quoted(actual))),
    }
}

/// Equal scalars. Integers compare exactly; other numbers compare as `f32`, the width the world holds them in.
fn same(expected: &Value, actual: &Value) -> bool {
    match (expected, actual) {
        (Value::Number(expected), Value::Number(actual)) if expected.is_f64() || actual.is_f64() => {
            expected.as_f64().map(|value| value as f32) == actual.as_f64().map(|value| value as f32)
        }
        _ => expected == actual,
    }
}

fn quoted(value: &Value) -> String {
    let mut text = value.to_string();
    if let Some((end, _)) = text.char_indices().nth(QUOTED) {
        text.truncate(end);
        text.push_str("...");
    }
    text
}

/// The events of `kind` the call did report, or every event when it reported none of that kind.
fn reported(events: &[Value], kind: Option<&Value>) -> String {
    let same_kind = events.iter().any(|event| event.get("kind") == kind);
    let listed: Vec<String> = events
        .iter()
        .filter(|event| !same_kind || event.get("kind") == kind)
        .map(|event| {
            let kind = event["kind"].as_str().unwrap_or("?");
            format!("{kind} {}", quoted(&event["detail"]))
        })
        .collect();
    if listed.is_empty() {
        return "the call reported no event".to_owned();
    }
    let more = listed.len().saturating_sub(LISTED_EVENTS);
    let shown = listed[..listed.len() - more].join(", ");
    if more == 0 { format!("it reported: {shown}") } else { format!("it reported: {shown} and {more} more") }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_state_expectation_needs_only_the_fields_it_names() {
        let answer = json!({ "state": { "action": "nod", "items": ["milk", "fan"], "queue": [], "speed": 0.1_f32 } });
        let check = |expected: Value| Expect::new("world_step", Some(expected), None).unwrap().check(&answer);
        for expected in
            [json!({}), json!({ "action": "nod" }), json!({ "items": ["fan"], "queue": [] }), json!({ "speed": 0.1 })]
        {
            assert_eq!(check(expected.clone()), Ok(()), "{expected}");
        }
        for (expected, message) in [
            (json!({ "action": "stand" }), r#"state.action: expected "stand", got "nod""#),
            (json!({ "items": ["sofa"] }), r#"state.items: expected it to hold "sofa", got ["milk","fan"]"#),
            (json!({ "items": [] }), r#"state.items: expected nothing, got ["milk","fan"]"#),
            (json!({ "face": 3 }), "state.face is not in the answer, which has: action, items, queue, speed"),
        ] {
            assert_eq!(check(expected), Err(format!("expectation failed: {message}")));
        }
    }

    #[test]
    fn a_tool_that_answers_a_list_expects_elements_of_it() {
        let answer = json!([{ "key": "milk", "price": 100 }, { "key": "fan", "price": 3000 }]);
        let check = |expected: Value| Expect::new("list_items", Some(expected), None).unwrap().check(&answer);
        assert_eq!(check(json!([{ "key": "fan" }])), Ok(()));
        let failed = check(json!([{ "key": "sofa" }])).unwrap_err();
        assert!(failed.starts_with(r#"expectation failed: answer: expected it to hold {"key":"sofa"}"#), "{failed}");
        for tool in LIST_TOOLS {
            assert!(Expect::new(tool, Some(json!({ "key": "fan" })), None).is_err(), "{tool}: no list meets an object");
        }
        assert!(Expect::new("world_state", Some(json!([])), None).is_err(), "no object answer meets a list");
    }

    #[test]
    fn an_event_expectation_matches_any_reported_event() {
        let answer = json!({ "events": [
            { "update": 1, "kind": "audio", "detail": "Cue" },
            { "update": 2, "kind": "action_started", "detail": "stand" },
        ] });
        let check = |expected: Value| Expect::new("world_step", None, Some(expected)).unwrap().check(&answer);
        assert_eq!(check(json!({ "kind": "action_started", "detail": "stand" })), Ok(()));
        let failed = check(json!({ "kind": "action_started", "detail": "nod" })).unwrap_err();
        assert!(failed.ends_with(r#"it reported: action_started "stand""#), "{failed}");
        assert!(Expect::new("world_state", None, Some(json!({}))).is_err());
        assert!(Expect::new("world_step", Some(json!("nod")), None).is_err());
    }
}
