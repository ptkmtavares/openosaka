use super::*;

/// Hex digits of a SHA-256 digest.
const SHA256_HEX_LEN: usize = 64;

#[derive(Clone)]
pub(crate) struct SourceInput {
    pub(super) sequence: u64,
    pub(crate) kind: String,
    pub(crate) fields: Vec<String>,
    pub(super) phase: Option<&'static str>,
}

#[derive(Clone)]
pub(crate) struct QueueInput {
    pub(crate) sequence: u64,
    pub(crate) phase: &'static str,
    pub(crate) context_slot: u32,
    pub(crate) source_mesh: String,
    pub(crate) source_transform: String,
    pub(super) epoch: u64,
    pub(super) camera_index: usize,
    pub(crate) far: f32,
    pub(crate) bucket_count: usize,
    pub(super) world_getter_sequence: u64,
}

#[derive(Clone)]
pub(crate) struct MaterialInput {
    pub(crate) sequence: u64,
    pub(crate) phase: &'static str,
    pub(crate) source_material: String,
    pub(crate) source_geometry: String,
    pub(crate) rgb: [f32; 3],
    pub(crate) transparency: f32,
    pub(crate) extra: Option<[f32; 4]>,
    pub(crate) flags: [u8; 3],
}

#[derive(Clone)]
pub(super) struct LightInput {
    pub(super) ambient: [f32; 4],
    pub(super) point: [f32; 4],
    pub(super) transform: String,
}

#[derive(Clone)]
pub(crate) struct UvInput {
    pub(crate) resource: String,
    pub(crate) values: [f32; 5],
    pub(super) source_epoch: u32,
    pub(super) cache_epoch: u32,
}

pub(super) struct RenderGateInput {
    pub(super) asset: String,
    pub(super) node: String,
    pub(super) value: f32,
}

#[derive(Clone)]
pub(crate) struct SkinConsumerInput {
    pub(crate) sequence: u64,
    pub(crate) phase: &'static str,
    pub(crate) node: String,
    pub(super) global_epoch: u64,
    pub(super) parent_serial_actual: u64,
    pub(super) caller_return: String,
    getter_return_ip: String,
    pub(crate) preparation_sequence: u64,
    pub(crate) material_sequence: u64,
    pub(crate) queue_sequence: u64,
    pub(crate) source_mesh: String,
    source_transform: String,
    pub(crate) source_material: String,
    pub(crate) source_geometry: String,
    pub(crate) material_pointer: u64,
    pub(crate) geometry_pointer: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CallbackKind {
    Input,
    Queue,
    Material,
    Uv,
    Ambient,
    Light,
    CameraController,
    Projection,
    Clear,
}

#[derive(Clone, Copy)]
pub(super) struct CallbackInput {
    pub(super) sequence: u64,
    pub(super) phase: &'static str,
    pub(super) kind: CallbackKind,
    pub(super) table_row: usize,
}

#[derive(Clone)]
pub(super) struct InstanceInput {
    pub(super) asset: String,
    pub(super) name: String,
    pub(super) scalars: [f32; 9],
    pub(super) attach_model_roots: bool,
}

#[derive(Clone)]
pub(super) struct ProjectionScalar {
    pub(super) owner: String,
    pub(super) field: String,
    pub(super) word: u32,
}

#[derive(Clone)]
pub(super) struct ProjectionInput {
    pub(super) sequence: u64,
    phase: &'static str,
    pub(super) camera_object: String,
    pub(super) caller_return: String,
    pub(super) arguments: [u32; 4],
    pub(super) scalars: [ProjectionScalar; 4],
}

#[derive(Clone)]
pub(super) struct CameraControllerInput {
    pub(super) sequence: u64,
    phase: &'static str,
    pub(super) outer: String,
    pub(super) return_sequence: u64,
    pub(super) dt: f32,
    pub(super) axis: i32,
    pub(super) target: [f32; 3],
    pub(super) scalar: f32,
    pub(super) timer: f32,
    pub(super) timeout: f32,
    pub(super) mode: u32,
    pub(super) fsm: u32,
    pub(super) mean: [f32; 3],
    pub(super) previous_mean: [f32; 3],
    pub(super) enabled: u32,
    pub(super) forced: u32,
}

#[derive(Clone)]
pub(crate) struct ClearInput {
    pub(super) sequence: u64,
    phase: &'static str,
    pub(super) site: String,
    pub(crate) flags: u32,
    pub(crate) color_argb: u32,
    pub(crate) depth: f32,
    pub(super) stencil: u32,
    pub(super) source_color: u32,
    pub(super) source_depth: u32,
}

#[derive(Clone)]
struct SourceCapture {
    observation_path: String,
    sha256: String,
}

/// Source-only inputs for the qualified ordered CPU scene. Expected values live
/// in the test comparison path and are deliberately not loaded here.
pub struct ReferenceInputs {
    pub(crate) calls: Vec<SourceInput>,
    pub(super) instances: Vec<InstanceInput>,
    pub(super) render_gates: Vec<RenderGateInput>,
    pub(super) environment_scalars: Vec<(String, String, [f32; 9])>,
    pub(super) callback_order: Vec<CallbackInput>,
    pub(crate) queue: Vec<QueueInput>,
    pub(crate) materials: Vec<MaterialInput>,
    pub(super) lights: Vec<LightInput>,
    pub(crate) uv: Vec<UvInput>,
    pub(crate) skin_consumers: Vec<SkinConsumerInput>,
    pub(super) skin_consumer_by_sequence: HashMap<(u64, &'static str), usize>,
    pub(crate) skin_consumers_by_draw: HashMap<(u64, u64, &'static str), Vec<usize>>,
    // Exact material callback rows grouped after each enqueue, in HGM submesh order.
    pub(crate) queue_materials: Vec<Vec<usize>>,
    pub(super) uv_phases: Vec<&'static str>,
    pub(super) projections: Vec<ProjectionInput>,
    pub(super) camera_controllers: Vec<CameraControllerInput>,
    // Both prepared phases use one declared owner configuration; its observed
    // reference provenance is not a fabricated marker API Clear event.
    pub(crate) clear_config: ClearInput,
    source_capture: SourceCapture,
    pub(crate) camera_rows: Vec<Vec<String>>,
}

fn read_tsv(directory: &Path, file: &str, columns: Option<usize>) -> Result<Vec<Vec<String>>, SceneError> {
    let path = directory.join(file);
    let text = std::fs::read_to_string(&path).map_err(|error| SceneError(format!("{}: {error}", path.display())))?;
    text.lines()
        .enumerate()
        .map(|(line, row)| {
            let fields: Vec<String> = row.split('\t').map(str::to_owned).collect();
            if let Some(expected) = columns
                && fields.len() != expected
            {
                return Err(SceneError(format!(
                    "{}:{}: expected {expected} columns, found {}",
                    path.display(),
                    line + 1,
                    fields.len()
                )));
            }
            if fields.is_empty() || fields.iter().any(|field| field.is_empty()) {
                return Err(SceneError(format!("{}:{}: empty source input field", path.display(), line + 1)));
            }
            Ok(fields)
        })
        .collect()
}

pub(crate) fn parse_value<T: std::str::FromStr>(raw: &str, context: &str) -> Result<T, SceneError> {
    raw.parse().map_err(|_| SceneError(format!("{context}: invalid source value {raw:?}")))
}

fn parse_source_address(raw: &str, context: &str) -> Result<u64, SceneError> {
    raw.strip_prefix("0x")
        .and_then(|digits| u64::from_str_radix(digits, 16).ok())
        .ok_or_else(|| SceneError(format!("{context}: invalid source address {raw:?}")))
}

fn parse_phase(raw: &str, context: &str) -> Result<&'static str, SceneError> {
    match raw {
        "marker" => Ok("marker"),
        "reference" => Ok("reference"),
        _ => Err(SceneError(format!("{context}: unsupported source phase {raw:?}"))),
    }
}

pub(super) fn parse_word_array<const N: usize>(raw: &str, context: &str) -> Result<[u32; N], SceneError> {
    let mut values = [0; N];
    let mut words = raw.split(',');
    for (index, value) in values.iter_mut().enumerate() {
        let word =
            words.next().ok_or_else(|| SceneError(format!("{context}: expected {N} source words, found {index}")))?;
        *value = parse_value(word, context)?;
    }
    if words.next().is_some() {
        return Err(SceneError(format!("{context}: expected exactly {N} source words")));
    }
    Ok(values)
}

pub(crate) fn parse_float_array<const N: usize>(raw: &str, context: &str) -> Result<[f32; N], SceneError> {
    Ok(parse_word_array::<N>(raw, context)?.map(f32::from_bits))
}

fn metadata_string(metadata: &str, key: &str) -> Result<String, SceneError> {
    let key = format!("\"{key}\"");
    let remainder = metadata
        .split_once(&key)
        .map(|(_, remainder)| remainder)
        .ok_or_else(|| SceneError(format!("metadata.json: missing {key}")))?;
    let value = remainder
        .trim_start()
        .strip_prefix(':')
        .ok_or_else(|| SceneError(format!("metadata.json: malformed {key}")))?;
    let value = value
        .trim_start()
        .strip_prefix('"')
        .ok_or_else(|| SceneError(format!("metadata.json: expected string {key}")))?;
    let mut result = String::new();
    let mut escaped = false;
    for character in value.chars() {
        if escaped {
            result.push(match character {
                '"' => '"',
                '\\' => '\\',
                '/' => '/',
                _ => return Err(SceneError(format!("metadata.json: unsupported escape in {key}"))),
            });
            escaped = false;
        } else {
            match character {
                '\\' => escaped = true,
                '"' => return Ok(result),
                _ => result.push(character),
            }
        }
    }
    Err(SceneError(format!("metadata.json: unterminated string {key}")))
}

#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
fn index_skin_consumers(
    calls: &[SourceInput],
    queue: &[QueueInput],
    materials: &[MaterialInput],
    queue_materials: &[Vec<usize>],
    skin_consumers: &[SkinConsumerInput],
) -> Result<(HashMap<(u64, &'static str), usize>, HashMap<(u64, u64, &'static str), Vec<usize>>), SceneError> {
    let mut skin_call_indices = HashMap::new();
    for (index, input) in calls.iter().enumerate().filter(|(_, input)| input.kind == "skin") {
        let phase = input.phase.ok_or_else(|| {
            SceneError(format!("inputs.tsv sequence {}: skin callback has no source phase", input.sequence))
        })?;
        if input.fields.len() != 4 || skin_call_indices.insert((input.sequence, phase), index).is_some() {
            return Err(SceneError(format!(
                "inputs.tsv sequence {} phase {phase}: duplicate or malformed skin callback",
                input.sequence
            )));
        }
    }

    let mut queue_indices = HashMap::with_capacity(queue.len());
    for (index, input) in queue.iter().enumerate() {
        if queue_indices.insert((input.sequence, input.phase), index).is_some() {
            return Err(SceneError(format!(
                "queue-inputs sequence {} phase {}: duplicated source sequence",
                input.sequence, input.phase
            )));
        }
    }
    let mut material_indices = HashMap::with_capacity(materials.len());
    for (index, input) in materials.iter().enumerate() {
        if material_indices.insert((input.sequence, input.phase), index).is_some() {
            return Err(SceneError(format!(
                "material-inputs sequence {} phase {}: duplicated source sequence",
                input.sequence, input.phase
            )));
        }
    }

    let mut seen_skin_calls = vec![false; calls.len()];
    let mut by_sequence = HashMap::with_capacity(skin_consumers.len());
    let mut by_draw = HashMap::<(u64, u64, &'static str), Vec<usize>>::new();
    let mut preparation_identity = HashMap::new();
    let mut draw_preparations = HashMap::new();
    let mut preparation_sequences = HashMap::<&'static str, Vec<u64>>::new();

    for (index, consumer) in skin_consumers.iter().enumerate() {
        let context = format!(
            "skin-consumer-inputs sequence {} phase {} prep {} material {} queue {}",
            consumer.sequence,
            consumer.phase,
            consumer.preparation_sequence,
            consumer.material_sequence,
            consumer.queue_sequence
        );
        if consumer.caller_return != "0x46aa8b"
            || !matches!(consumer.getter_return_ip.as_str(), "0x46334d" | "0x4633bf")
        {
            return Err(SceneError(format!(
                "{context}: getter callsite {}/{} differs from the qualified direct palette loop",
                consumer.caller_return, consumer.getter_return_ip
            )));
        }
        if consumer.material_pointer == 0 || consumer.geometry_pointer == 0 {
            return Err(SceneError(format!("{context}: null material or geometry identity")));
        }
        if consumer.material_sequence.checked_add(1) != Some(consumer.preparation_sequence) {
            return Err(SceneError(format!("{context}: palette preparation is not adjacent to its material dispatch")));
        }
        let call_index = *skin_call_indices
            .get(&(consumer.sequence, consumer.phase))
            .ok_or_else(|| SceneError(format!("{context}: no exact inputs.tsv skin row")))?;
        if seen_skin_calls[call_index] {
            return Err(SceneError(format!("{context}: skin input row is linked more than once")));
        }
        seen_skin_calls[call_index] = true;
        let call = &calls[call_index];
        if call.fields[2] != consumer.node || call.fields[3] != consumer.phase {
            return Err(SceneError(format!(
                "{context}: source node/phase {}/{} differs from inputs.tsv {}/{}",
                consumer.node, consumer.phase, call.fields[2], call.fields[3]
            )));
        }

        let queue_index = *queue_indices
            .get(&(consumer.queue_sequence, consumer.phase))
            .ok_or_else(|| SceneError(format!("{context}: source enqueue row is missing")))?;
        let queue_input = &queue[queue_index];
        if !source_name_matches(&consumer.source_mesh, &queue_input.source_mesh)
            || !source_name_matches(&consumer.source_transform, &queue_input.source_transform)
        {
            return Err(SceneError(format!(
                "{context}: mesh/transform identity {}/{} differs from source enqueue {}/{}",
                consumer.source_mesh, consumer.source_transform, queue_input.source_mesh, queue_input.source_transform
            )));
        }

        let material_index = *material_indices
            .get(&(consumer.material_sequence, consumer.phase))
            .ok_or_else(|| SceneError(format!("{context}: source material dispatch is missing")))?;
        let material = &materials[material_index];
        if !source_name_matches(&consumer.source_material, &material.source_material)
            || !source_name_matches(&consumer.source_geometry, &material.source_geometry)
            || !queue_materials[queue_index].contains(&material_index)
        {
            return Err(SceneError(format!(
                "{context}: exact material/geometry identity {}/{} does not belong to queue's callback span",
                consumer.source_material, consumer.source_geometry
            )));
        }
        if consumer.global_epoch != queue_input.epoch {
            return Err(SceneError(format!(
                "{context}: getter global epoch {} differs from enqueue epoch {} (parent serial {})",
                consumer.global_epoch, queue_input.epoch, consumer.parent_serial_actual
            )));
        }

        let preparation_key = (consumer.phase, consumer.preparation_sequence);
        let identity =
            (consumer.queue_sequence, consumer.material_sequence, consumer.material_pointer, consumer.geometry_pointer);
        if preparation_identity.insert(preparation_key, identity).is_some_and(|previous| previous != identity) {
            return Err(SceneError(format!(
                "{context}: one palette preparation resolves to multiple source consumers"
            )));
        }
        let draw_key = (consumer.queue_sequence, consumer.material_sequence, consumer.phase);
        if draw_preparations
            .insert(draw_key, consumer.preparation_sequence)
            .is_some_and(|previous| previous != consumer.preparation_sequence)
        {
            return Err(SceneError(format!("{context}: one source draw has multiple palette preparations")));
        }
        if by_sequence.insert((consumer.sequence, consumer.phase), index).is_some() {
            return Err(SceneError(format!("{context}: duplicated source getter sequence")));
        }
        by_draw.entry(draw_key).or_default().push(index);
        preparation_sequences.entry(consumer.phase).or_default().push(consumer.preparation_sequence);
    }

    if seen_skin_calls.iter().enumerate().any(|(index, seen)| calls[index].kind == "skin" && !*seen) {
        return Err(SceneError("skin-consumer-inputs.tsv: an inputs.tsv skin row is unlinked".into()));
    }
    if by_sequence.len() != skin_call_indices.len() {
        return Err(SceneError(format!(
            "skin-consumer-inputs.tsv: linked {} of {} skin callbacks",
            by_sequence.len(),
            skin_call_indices.len()
        )));
    }

    for sequences in preparation_sequences.values_mut() {
        sequences.sort_unstable();
        sequences.dedup();
    }
    for consumer in skin_consumers {
        let sequences = &preparation_sequences[&consumer.phase];
        let preparation_index = sequences.binary_search(&consumer.preparation_sequence).map_err(|_| {
            SceneError(format!(
                "skin-consumer-inputs sequence {}: preparation sequence is not indexed",
                consumer.sequence
            ))
        })?;
        let next_material_dispatch = sequences.get(preparation_index + 1).and_then(|next| next.checked_sub(1));
        if consumer.sequence < consumer.preparation_sequence
            || next_material_dispatch.is_some_and(|next| consumer.sequence >= next)
        {
            return Err(SceneError(format!(
                "skin-consumer-inputs sequence {}: getter is outside its exact preparation interval",
                consumer.sequence
            )));
        }
    }
    for consumers in by_draw.values_mut() {
        consumers.sort_unstable_by_key(|index| skin_consumers[*index].sequence);
    }
    Ok((by_sequence, by_draw))
}

impl ReferenceInputs {
    /// Parses the fixture tables (`*.tsv` and the capture metadata) in `directory`; any missing or malformed row is an error.
    pub fn load(directory: &Path) -> Result<Self, SceneError> {
        let callback_rows = read_tsv(directory, "callback-order.tsv", Some(4))?;
        let callback_order = callback_rows
            .into_iter()
            .map(|row| {
                Ok(CallbackInput {
                    sequence: parse_value(&row[0], "callback-order sequence")?,
                    phase: parse_phase(&row[1], "callback-order")?,
                    kind: match row[2].as_str() {
                        "input" => CallbackKind::Input,
                        "queue" => CallbackKind::Queue,
                        "material" => CallbackKind::Material,
                        "uv" => CallbackKind::Uv,
                        "ambient" => CallbackKind::Ambient,
                        "light" => CallbackKind::Light,
                        "camera-controller" => CallbackKind::CameraController,
                        "projection" => CallbackKind::Projection,
                        "clear" => CallbackKind::Clear,
                        other => {
                            return Err(SceneError(format!(
                                "callback-order sequence {}: unsupported source callback kind {other:?}",
                                row[0]
                            )));
                        }
                    },
                    table_row: parse_value(&row[3], "callback-order table row")?,
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;

        let mut input_phases = HashMap::new();
        for callback in &callback_order {
            if callback.kind == CallbackKind::Input
                && (callback.table_row == 0 || input_phases.insert(callback.table_row, callback.phase).is_some())
            {
                return Err(SceneError(format!(
                    "callback-order sequence {}: duplicate or zero inputs.tsv row {}",
                    callback.sequence, callback.table_row
                )));
            }
        }
        let raw_calls = read_tsv(directory, "inputs.tsv", None)?;
        let calls = raw_calls
            .into_iter()
            .enumerate()
            .map(|(index, fields)| {
                if fields.len() < 2 {
                    return Err(SceneError(format!("inputs.tsv:{}: expected kind and sequence", index + 1)));
                }
                let kind = fields[0].clone();
                let sequence = parse_value(&fields[1], &format!("inputs.tsv:{} sequence", index + 1))?;
                Ok(SourceInput { sequence, kind, fields, phase: input_phases.get(&(index + 1)).copied() })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        if !input_phases.is_empty() && input_phases.len() != calls.len() {
            return Err(SceneError(format!(
                "callback-order inputs.tsv links {} rows, expected {}",
                input_phases.len(),
                calls.len()
            )));
        }

        let instances = read_tsv(directory, "instance-inputs.tsv", Some(4))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("instance-inputs.tsv:{}", index + 1);
                let attach_model_roots = match row[3].as_str() {
                    "0" => false,
                    "1" => true,
                    _ => return Err(SceneError(format!("{context}: invalid root attachment flag {}", row[3]))),
                };
                Ok(InstanceInput {
                    asset: row[0].clone(),
                    name: row[1].clone(),
                    scalars: parse_float_array(&row[2], &context)?,
                    attach_model_roots,
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        let render_gates = read_tsv(directory, "render-gate-inputs.tsv", Some(3))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("render-gate-inputs.tsv:{}", index + 1);
                let value = f32::from_bits(parse_value(&row[2], &context)?);
                if !value.is_finite() {
                    return Err(SceneError(format!("{context}: non-finite source owner scalar")));
                }
                Ok(RenderGateInput { asset: row[0].clone(), node: row[1].clone(), value })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        let environment_scalars = read_tsv(directory, "environment-scalar-inputs.tsv", Some(3))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("environment-scalar-inputs.tsv:{}", index + 1);
                let scalars = parse_float_array(&row[2], &context)?;
                Ok((row[0].clone(), row[1].clone(), scalars))
            })
            .collect::<Result<Vec<_>, SceneError>>()?;

        let queue = read_tsv(directory, "queue-inputs.tsv", Some(10))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("queue-inputs.tsv:{}", index + 1);
                let bucket_count: usize = parse_value(&row[8], &context)?;
                let far = f32::from_bits(parse_value(&row[7], &context)?);
                if bucket_count == 0 || !far.is_finite() || far <= 0.0 {
                    return Err(SceneError(format!("{context}: invalid source far/bucket count")));
                }
                Ok(QueueInput {
                    sequence: parse_value(&row[0], &context)?,
                    phase: parse_phase(&row[1], &context)?,
                    context_slot: parse_value(&row[2], &context)?,
                    source_mesh: row[3].clone(),
                    source_transform: row[4].clone(),
                    epoch: parse_value(&row[5], &context)?,
                    camera_index: parse_value(&row[6], &context)?,
                    far,
                    bucket_count,
                    world_getter_sequence: parse_value(&row[9], &context)?,
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;

        let materials = read_tsv(directory, "material-inputs.tsv", Some(10))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("material-inputs.tsv:{}", index + 1);
                let extra = if row[5] == "-" { None } else { Some(parse_float_array(&row[5], &context)?) };
                Ok(MaterialInput {
                    sequence: parse_value(&row[0], &context)?,
                    phase: parse_phase(&row[1], &context)?,
                    source_material: row[2].clone(),
                    source_geometry: row[3].clone(),
                    rgb: parse_float_array(&row[4], &context)?,
                    transparency: parse_float_array::<1>(&row[9], &context)?[0],
                    extra,
                    flags: [
                        u8::try_from(parse_value::<u32>(&row[6], &context)?)
                            .map_err(|_| SceneError(format!("{context}: flag60 exceeds one byte")))?,
                        u8::try_from(parse_value::<u32>(&row[7], &context)?)
                            .map_err(|_| SceneError(format!("{context}: flag61 exceeds one byte")))?,
                        u8::try_from(parse_value::<u32>(&row[8], &context)?)
                            .map_err(|_| SceneError(format!("{context}: geometry41 exceeds one byte")))?,
                    ],
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        let profile = directory
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| SceneError("source fixture directory has no UTF-8 profile name".into()))?;
        if !matches!(profile, "queue-v34" | "queue-v35") {
            return Err(SceneError(format!("unsupported source queue fixture profile {profile:?}")));
        }
        let skin_consumers = read_tsv(directory, "skin-consumer-inputs.tsv", Some(17))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("skin-consumer-inputs.tsv:{}", index + 1);
                if row[0] != profile {
                    return Err(SceneError(format!(
                        "{context}: profile {:?} differs from fixture directory {profile:?}",
                        row[0]
                    )));
                }
                Ok(SkinConsumerInput {
                    sequence: parse_value(&row[1], &context)?,
                    phase: parse_phase(&row[2], &context)?,
                    node: row[3].clone(),
                    global_epoch: parse_value(&row[4], &context)?,
                    parent_serial_actual: parse_value(&row[5], &context)?,
                    caller_return: row[6].clone(),
                    getter_return_ip: row[7].clone(),
                    preparation_sequence: parse_value(&row[8], &context)?,
                    material_sequence: parse_value(&row[9], &context)?,
                    queue_sequence: parse_value(&row[10], &context)?,
                    source_mesh: row[11].clone(),
                    source_transform: row[12].clone(),
                    source_material: row[13].clone(),
                    source_geometry: row[14].clone(),
                    material_pointer: parse_source_address(&row[15], &context)?,
                    geometry_pointer: parse_source_address(&row[16], &context)?,
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;

        let lights = read_tsv(directory, "light-inputs.tsv", Some(3))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("light-inputs.tsv:{}", index + 1);
                Ok(LightInput {
                    ambient: parse_float_array(&row[0], &context)?,
                    point: parse_float_array(&row[1], &context)?,
                    transform: row[2].clone(),
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;

        let uv = read_tsv(directory, "uv-inputs.tsv", Some(4))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("uv-inputs.tsv:{}", index + 1);
                Ok(UvInput {
                    resource: row[0].clone(),
                    values: parse_float_array(&row[1], &context)?,
                    source_epoch: parse_value(&row[2], &context)?,
                    cache_epoch: parse_value(&row[3], &context)?,
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;

        let projections = read_tsv(directory, "projection-inputs.tsv", Some(20))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("projection-inputs.tsv:{}", index + 1);
                let scalar = |offset: usize| -> Result<ProjectionScalar, SceneError> {
                    Ok(ProjectionScalar {
                        owner: row[offset].clone(),
                        field: row[offset + 1].clone(),
                        word: parse_value(&row[offset + 2], &context)?,
                    })
                };
                Ok(ProjectionInput {
                    sequence: parse_value(&row[0], &context)?,
                    phase: parse_phase(&row[1], &context)?,
                    camera_object: row[2].clone(),
                    caller_return: row[3].clone(),
                    arguments: [
                        parse_value(&row[4], &context)?,
                        parse_value(&row[5], &context)?,
                        parse_value(&row[6], &context)?,
                        parse_value(&row[7], &context)?,
                    ],
                    scalars: [scalar(8)?, scalar(11)?, scalar(14)?, scalar(17)?],
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        for projection in &projections {
            if projection.scalars.iter().any(|scalar| {
                scalar.owner.is_empty() || scalar.field.is_empty() || !f32::from_bits(scalar.word).is_finite()
            }) || projection.arguments.iter().any(|word| !f32::from_bits(*word).is_finite())
            {
                return Err(SceneError(format!(
                    "projection-inputs.tsv sequence {}: invalid source-owned projection scalar",
                    projection.sequence
                )));
            }
        }

        let camera_controllers = read_tsv(directory, "camera-controller-inputs.tsv", Some(16))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("camera-controller-inputs.tsv:{}", index + 1);
                let axis = parse_value::<u32>(&row[5], &context)? as i32;
                Ok(CameraControllerInput {
                    sequence: parse_value(&row[0], &context)?,
                    phase: parse_phase(&row[1], &context)?,
                    outer: row[2].clone(),
                    return_sequence: parse_value(&row[3], &context)?,
                    dt: f32::from_bits(parse_value(&row[4], &context)?),
                    axis,
                    target: parse_float_array(&row[6], &context)?,
                    scalar: f32::from_bits(parse_value(&row[7], &context)?),
                    timer: f32::from_bits(parse_value(&row[8], &context)?),
                    timeout: f32::from_bits(parse_value(&row[9], &context)?),
                    mode: parse_value(&row[10], &context)?,
                    fsm: parse_value(&row[11], &context)?,
                    mean: parse_float_array(&row[12], &context)?,
                    previous_mean: parse_float_array(&row[13], &context)?,
                    enabled: parse_value(&row[14], &context)?,
                    forced: parse_value(&row[15], &context)?,
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        for input in &camera_controllers {
            if [input.dt, input.scalar, input.timer, input.timeout]
                .iter()
                .chain(input.target.iter())
                .chain(input.mean.iter())
                .chain(input.previous_mean.iter())
                .any(|value| !value.is_finite())
                || input.dt < 0.0
                || input.timeout <= 0.0
            {
                return Err(SceneError(format!(
                    "camera-controller-inputs sequence {}: invalid source scalar state",
                    input.sequence
                )));
            }
        }

        let clears = read_tsv(directory, "clear-inputs.tsv", Some(9))?
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let context = format!("clear-inputs.tsv:{}", index + 1);
                Ok(ClearInput {
                    sequence: parse_value(&row[0], &context)?,
                    phase: parse_phase(&row[1], &context)?,
                    site: row[2].clone(),
                    flags: parse_value(&row[3], &context)?,
                    color_argb: parse_value(&row[4], &context)?,
                    depth: f32::from_bits(parse_value(&row[5], &context)?),
                    stencil: parse_value(&row[6], &context)?,
                    source_color: parse_value(&row[7], &context)?,
                    source_depth: parse_value(&row[8], &context)?,
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        for clear in &clears {
            if !clear.depth.is_finite() {
                return Err(SceneError(format!("clear-inputs sequence {}: non-finite source depth", clear.sequence)));
            }
        }

        for callback in &callback_order {
            if callback.table_row == 0 {
                return Err(SceneError(format!(
                    "callback-order sequence {}: table rows are one-based",
                    callback.sequence
                )));
            }
            let source_sequence = match callback.kind {
                CallbackKind::Input => calls.get(callback.table_row - 1).map(|row| (row.sequence, row.phase)),
                CallbackKind::Queue => queue.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase))),
                CallbackKind::Material => {
                    materials.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase)))
                }
                CallbackKind::Projection => {
                    projections.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase)))
                }
                CallbackKind::CameraController => {
                    camera_controllers.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase)))
                }
                CallbackKind::Clear => clears.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase))),
                CallbackKind::Uv => {
                    (callback.table_row <= uv.len()).then_some((callback.sequence, Some(callback.phase)))
                }
                CallbackKind::Ambient | CallbackKind::Light => {
                    (callback.table_row <= lights.len()).then_some((callback.sequence, Some(callback.phase)))
                }
            }
            .ok_or_else(|| {
                SceneError(format!(
                    "callback-order sequence {}: {:?} row {} is out of range",
                    callback.sequence, callback.kind, callback.table_row
                ))
            })?;
            if source_sequence.0 != callback.sequence || source_sequence.1 != Some(callback.phase) {
                return Err(SceneError(format!(
                    "callback-order sequence {}: {:?} row {} sequence/phase mismatch",
                    callback.sequence, callback.kind, callback.table_row
                )));
            }
        }
        let [clear_config]: [ClearInput; 1] = clears.try_into().map_err(|rows: Vec<ClearInput>| {
            SceneError(format!(
                "clear-inputs.tsv: shared scene configuration requires one measured reference Clear, found {}",
                rows.len()
            ))
        })?;
        if clear_config.phase != "reference" {
            return Err(SceneError(
                "clear-inputs.tsv: shared scene configuration requires reference Clear provenance".into(),
            ));
        }
        if callback_order.windows(2).any(|pair| pair[0].sequence > pair[1].sequence) {
            return Err(SceneError("callback-order.tsv: source events are not sequence ordered".into()));
        }
        if input_phases.len() != calls.len() {
            return Err(SceneError(format!(
                "callback-order inputs.tsv links {} rows, expected {}",
                input_phases.len(),
                calls.len()
            )));
        }
        let mut queue_materials = vec![Vec::new(); queue.len()];
        let mut seen_queues = vec![false; queue.len()];
        let mut seen_materials = vec![false; materials.len()];
        let mut uv_phases = vec![None; uv.len()];
        let mut active_queue = None;
        for callback in &callback_order {
            match callback.kind {
                CallbackKind::Queue => {
                    let index = callback.table_row - 1;
                    if seen_queues[index] {
                        return Err(SceneError(format!(
                            "callback-order sequence {}: queue row {} is repeated",
                            callback.sequence, callback.table_row
                        )));
                    }
                    seen_queues[index] = true;
                    active_queue = Some(index);
                }
                CallbackKind::Material => {
                    let material_index = callback.table_row - 1;
                    let queue_index = active_queue.ok_or_else(|| {
                        SceneError(format!(
                            "callback-order sequence {}: material row {} has no preceding enqueue",
                            callback.sequence, callback.table_row
                        ))
                    })?;
                    if queue[queue_index].phase != callback.phase {
                        return Err(SceneError(format!(
                            "callback-order sequence {}: material row {} crosses the enqueue phase",
                            callback.sequence, callback.table_row
                        )));
                    }
                    if seen_materials[material_index] {
                        return Err(SceneError(format!(
                            "callback-order sequence {}: material row {} is repeated",
                            callback.sequence, callback.table_row
                        )));
                    }
                    seen_materials[material_index] = true;
                    queue_materials[queue_index].push(material_index);
                }
                CallbackKind::Uv => {
                    let index = callback.table_row - 1;
                    if uv_phases[index].replace(callback.phase).is_some() {
                        return Err(SceneError(format!(
                            "callback-order sequence {}: UV row {} is repeated",
                            callback.sequence, callback.table_row
                        )));
                    }
                }
                _ => {}
            }
        }
        if seen_queues.iter().any(|seen| !seen)
            || seen_materials.iter().any(|seen| !seen)
            || uv_phases.iter().any(Option::is_none)
        {
            return Err(SceneError(
                "callback-order.tsv: queue, material, or UV rows are not linked exactly once".into(),
            ));
        }
        let uv_phases = uv_phases.into_iter().map(Option::unwrap).collect();
        let (skin_consumer_by_sequence, skin_consumers_by_draw) =
            index_skin_consumers(&calls, &queue, &materials, &queue_materials, &skin_consumers)?;

        let metadata_path = directory.join("metadata.json");
        let metadata = std::fs::read_to_string(&metadata_path)
            .map_err(|error| SceneError(format!("{}: {error}", metadata_path.display())))?;
        let observation_path = metadata_string(&metadata, "source_observation")?;
        let metadata_sha = metadata_string(&metadata, "source_observation_sha256")?;
        let receipt_path = directory.join("capture.sha256");
        let sha256 = std::fs::read_to_string(&receipt_path)
            .map_err(|error| SceneError(format!("{}: {error}", receipt_path.display())))?
            .trim()
            .to_owned();
        if sha256.len() != SHA256_HEX_LEN
            || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            || sha256 != metadata_sha
        {
            return Err(SceneError("capture.sha256: invalid or inconsistent source observation hash".into()));
        }
        let source_capture = SourceCapture { observation_path, sha256 };
        let camera_rows = read_tsv(directory, "camera-inputs.tsv", None)?;
        Ok(Self {
            calls,
            queue,
            instances,
            render_gates,
            environment_scalars,
            materials,
            lights,
            uv,
            skin_consumers,
            skin_consumer_by_sequence,
            skin_consumers_by_draw,
            callback_order,
            queue_materials,
            uv_phases,
            projections,
            camera_controllers,
            clear_config,
            source_capture,
            camera_rows,
        })
    }

    /// Path of the source observation the fixtures were captured from, as the capture metadata records it.
    pub fn source_observation_path(&self) -> &str {
        &self.source_capture.observation_path
    }

    /// SHA-256 of the source capture, as the capture metadata records it.
    pub fn source_capture_sha256(&self) -> &str {
        &self.source_capture.sha256
    }
}
