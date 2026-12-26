//! `effects`: the bursts of particles a clip plays. Each names a `models/<NAME>.particles.toml` of the mod, the frame it
//! begins at and where; the burst writes tracks for the nodes of its own model.

use super::keys::Reader;
use super::{Project, map};
use crate::modpack::anim_in::Track;
use crate::modpack::particles::Burst;
use serde_json::Value;
use std::collections::HashSet;

/// The file of the burst `name` of the mod `project`.
pub(super) fn file<'p>(project: &Project<'p>, name: &str) -> Option<&'p String> {
    project.files.iter().find(|rel| {
        let stem = rel.strip_prefix("models/").and_then(|rest| rest.rsplit_once('.'));
        stem.is_some_and(|(stem, extension)| {
            extension.eq_ignore_ascii_case("toml")
                && stem.rsplit_once('.').is_some_and(|(model, kind)| {
                    kind.eq_ignore_ascii_case("particles") && model.rsplit('/').next() == Some(name)
                })
        })
    })
}

/// The tracks of the bursts of `value`, for a clip of `reader`'s period.
pub(super) fn tracks(reader: &Reader<'_>, value: &Value, project: Option<&Project<'_>>) -> Result<Vec<Track>, String> {
    const FIELDS: [&str; 3] = ["particles", "frame", "at"];
    let list = value.as_array().ok_or("effects: expected a list of { \"particles\", \"frame\", \"at\" }")?;
    let project = project.ok_or("effects: the bursts are files of a mod: write the clip into its `anims/`")?;
    let mut tracks = Vec::new();
    let mut played = HashSet::new();
    for (index, effect) in list.iter().enumerate() {
        let here = format!("effects[{index}]");
        let effect = map(effect, &here)?;
        if let Some(field) = effect.keys().find(|field| !FIELDS.contains(&field.as_str())) {
            return Err(format!("{here}: unknown value `{field}` (one of {})", FIELDS.join(", ")));
        }
        let name = effect.get("particles").and_then(Value::as_str);
        let name = name.ok_or_else(|| format!("{here}: `particles` is the name of a models/<NAME>.particles.toml"))?;
        let rel = file(project, name).ok_or_else(|| format!("{here}: the mod has no models/{name}.particles.toml"))?;
        if !played.insert(name) {
            return Err(format!("{here}: `{name}` is played twice in one clip, and its particles are one set"));
        }
        let frame = effect.get("frame").map_or(Ok(0.0), |frame| reader.number(frame, &format!("{here}.frame")))?;
        let at = effect.get("at").ok_or_else(|| format!("{here}: `at` is missing: a place, or [x, y, z]"))?;
        let at = match at.as_str() {
            Some(place) => {
                reader
                    .places
                    .get(place)
                    .ok_or_else(|| format!("{here}.at: no place `{place}` in places.toml"))?
                    .position
            }
            None => reader.vector(at, &format!("{here}.at"))?.map(|value| value as f32),
        };
        let burst = (project.read)(rel).and_then(|text| Burst::parse(name, &text));
        let burst = burst.map_err(|error| format!("{rel}: {error}"))?;
        let own = burst.tracks(frame as f32, at, reader.period as f32);
        tracks.extend(own.map_err(|error| format!("{here}: {error}"))?);
    }
    Ok(tracks)
}
