use super::{HashMap, Path, SceneError, contract, source_name_matches};

#[path = "input_rows.rs"]
mod input_rows;
use input_rows::{
    load_callback_order, load_calls, load_camera_controllers, load_clears, load_environment_scalars, load_instances,
    load_lights, load_materials, load_projections, load_queue, load_render_gates, load_skin_consumers, load_uv,
};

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
    let text = std::fs::read_to_string(&path).map_err(|error| contract(format!("{}: {error}", path.display())))?;
    text.lines()
        .enumerate()
        .map(|(line, row)| {
            let fields: Vec<String> = row.split('\t').map(str::to_owned).collect();
            if let Some(expected) = columns
                && fields.len() != expected
            {
                return Err(contract(format!(
                    "{}:{}: expected {expected} columns, found {}",
                    path.display(),
                    line + 1,
                    fields.len()
                )));
            }
            if fields.is_empty() || fields.iter().any(|field| field.is_empty()) {
                return Err(contract(format!("{}:{}: empty source input field", path.display(), line + 1)));
            }
            Ok(fields)
        })
        .collect()
}

pub(crate) fn parse_value<T: std::str::FromStr>(raw: &str, context: &str) -> Result<T, SceneError> {
    raw.parse().map_err(|_| contract(format!("{context}: invalid source value {raw:?}")))
}

fn parse_source_address(raw: &str, context: &str) -> Result<u64, SceneError> {
    raw.strip_prefix("0x")
        .and_then(|digits| u64::from_str_radix(digits, 16).ok())
        .ok_or_else(|| contract(format!("{context}: invalid source address {raw:?}")))
}

fn parse_phase(raw: &str, context: &str) -> Result<&'static str, SceneError> {
    match raw {
        "marker" => Ok("marker"),
        "reference" => Ok("reference"),
        _ => Err(contract(format!("{context}: unsupported source phase {raw:?}"))),
    }
}

pub(super) fn parse_word_array<const N: usize>(raw: &str, context: &str) -> Result<[u32; N], SceneError> {
    let mut values = [0; N];
    let mut words = raw.split(',');
    for (index, value) in values.iter_mut().enumerate() {
        let word =
            words.next().ok_or_else(|| contract(format!("{context}: expected {N} source words, found {index}")))?;
        *value = parse_value(word, context)?;
    }
    if words.next().is_some() {
        return Err(contract(format!("{context}: expected exactly {N} source words")));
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
        .ok_or_else(|| contract(format!("metadata.json: missing {key}")))?;
    let value =
        remainder.trim_start().strip_prefix(':').ok_or_else(|| contract(format!("metadata.json: malformed {key}")))?;
    let value = value
        .trim_start()
        .strip_prefix('"')
        .ok_or_else(|| contract(format!("metadata.json: expected string {key}")))?;
    let mut result = String::new();
    let mut escaped = false;
    for character in value.chars() {
        if escaped {
            result.push(match character {
                '"' => '"',
                '\\' => '\\',
                '/' => '/',
                _ => return Err(contract(format!("metadata.json: unsupported escape in {key}"))),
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
    Err(contract(format!("metadata.json: unterminated string {key}")))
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
            contract(format!("inputs.tsv sequence {}: skin callback has no source phase", input.sequence))
        })?;
        if input.fields.len() != 4 || skin_call_indices.insert((input.sequence, phase), index).is_some() {
            return Err(contract(format!(
                "inputs.tsv sequence {} phase {phase}: duplicate or malformed skin callback",
                input.sequence
            )));
        }
    }

    let mut queue_indices = HashMap::with_capacity(queue.len());
    for (index, input) in queue.iter().enumerate() {
        if queue_indices.insert((input.sequence, input.phase), index).is_some() {
            return Err(contract(format!(
                "queue-inputs sequence {} phase {}: duplicated source sequence",
                input.sequence, input.phase
            )));
        }
    }
    let mut material_indices = HashMap::with_capacity(materials.len());
    for (index, input) in materials.iter().enumerate() {
        if material_indices.insert((input.sequence, input.phase), index).is_some() {
            return Err(contract(format!(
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
            return Err(contract(format!(
                "{context}: getter callsite {}/{} differs from the qualified direct palette loop",
                consumer.caller_return, consumer.getter_return_ip
            )));
        }
        if consumer.material_pointer == 0 || consumer.geometry_pointer == 0 {
            return Err(contract(format!("{context}: null material or geometry identity")));
        }
        if consumer.material_sequence.checked_add(1) != Some(consumer.preparation_sequence) {
            return Err(contract(format!("{context}: palette preparation is not adjacent to its material dispatch")));
        }
        let call_index = *skin_call_indices
            .get(&(consumer.sequence, consumer.phase))
            .ok_or_else(|| contract(format!("{context}: no exact inputs.tsv skin row")))?;
        if seen_skin_calls[call_index] {
            return Err(contract(format!("{context}: skin input row is linked more than once")));
        }
        seen_skin_calls[call_index] = true;
        let call = &calls[call_index];
        if call.fields[2] != consumer.node || call.fields[3] != consumer.phase {
            return Err(contract(format!(
                "{context}: source node/phase {}/{} differs from inputs.tsv {}/{}",
                consumer.node, consumer.phase, call.fields[2], call.fields[3]
            )));
        }

        let queue_index = *queue_indices
            .get(&(consumer.queue_sequence, consumer.phase))
            .ok_or_else(|| contract(format!("{context}: source enqueue row is missing")))?;
        let queue_input = &queue[queue_index];
        if !source_name_matches(&consumer.source_mesh, &queue_input.source_mesh)
            || !source_name_matches(&consumer.source_transform, &queue_input.source_transform)
        {
            return Err(contract(format!(
                "{context}: mesh/transform identity {}/{} differs from source enqueue {}/{}",
                consumer.source_mesh, consumer.source_transform, queue_input.source_mesh, queue_input.source_transform
            )));
        }

        let material_index = *material_indices
            .get(&(consumer.material_sequence, consumer.phase))
            .ok_or_else(|| contract(format!("{context}: source material dispatch is missing")))?;
        let material = &materials[material_index];
        if !source_name_matches(&consumer.source_material, &material.source_material)
            || !source_name_matches(&consumer.source_geometry, &material.source_geometry)
            || !queue_materials[queue_index].contains(&material_index)
        {
            return Err(contract(format!(
                "{context}: exact material/geometry identity {}/{} does not belong to queue's callback span",
                consumer.source_material, consumer.source_geometry
            )));
        }
        if consumer.global_epoch != queue_input.epoch {
            return Err(contract(format!(
                "{context}: getter global epoch {} differs from enqueue epoch {} (parent serial {})",
                consumer.global_epoch, queue_input.epoch, consumer.parent_serial_actual
            )));
        }

        let preparation_key = (consumer.phase, consumer.preparation_sequence);
        let identity =
            (consumer.queue_sequence, consumer.material_sequence, consumer.material_pointer, consumer.geometry_pointer);
        if preparation_identity.insert(preparation_key, identity).is_some_and(|previous| previous != identity) {
            return Err(contract(format!("{context}: one palette preparation resolves to multiple source consumers")));
        }
        let draw_key = (consumer.queue_sequence, consumer.material_sequence, consumer.phase);
        if draw_preparations
            .insert(draw_key, consumer.preparation_sequence)
            .is_some_and(|previous| previous != consumer.preparation_sequence)
        {
            return Err(contract(format!("{context}: one source draw has multiple palette preparations")));
        }
        if by_sequence.insert((consumer.sequence, consumer.phase), index).is_some() {
            return Err(contract(format!("{context}: duplicated source getter sequence")));
        }
        by_draw.entry(draw_key).or_default().push(index);
        preparation_sequences.entry(consumer.phase).or_default().push(consumer.preparation_sequence);
    }

    if seen_skin_calls.iter().enumerate().any(|(index, seen)| calls[index].kind == "skin" && !*seen) {
        return Err(contract("skin-consumer-inputs.tsv: an inputs.tsv skin row is unlinked".into()));
    }
    if by_sequence.len() != skin_call_indices.len() {
        return Err(contract(format!(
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
            contract(format!(
                "skin-consumer-inputs sequence {}: preparation sequence is not indexed",
                consumer.sequence
            ))
        })?;
        let next_material_dispatch = sequences.get(preparation_index + 1).and_then(|next| next.checked_sub(1));
        if consumer.sequence < consumer.preparation_sequence
            || next_material_dispatch.is_some_and(|next| consumer.sequence >= next)
        {
            return Err(contract(format!(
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
        let callback_order = load_callback_order(directory)?;

        let mut input_phases = HashMap::new();
        for callback in &callback_order {
            if callback.kind == CallbackKind::Input
                && (callback.table_row == 0 || input_phases.insert(callback.table_row, callback.phase).is_some())
            {
                return Err(contract(format!(
                    "callback-order sequence {}: duplicate or zero inputs.tsv row {}",
                    callback.sequence, callback.table_row
                )));
            }
        }
        let calls = load_calls(directory, &input_phases)?;
        if !input_phases.is_empty() && input_phases.len() != calls.len() {
            return Err(contract(format!(
                "callback-order inputs.tsv links {} rows, expected {}",
                input_phases.len(),
                calls.len()
            )));
        }

        let instances = load_instances(directory)?;
        let render_gates = load_render_gates(directory)?;
        let environment_scalars = load_environment_scalars(directory)?;

        let queue = load_queue(directory)?;

        let materials = load_materials(directory)?;
        let skin_consumers = load_skin_consumers(directory)?;

        let lights = load_lights(directory)?;

        let uv = load_uv(directory)?;

        let projections = load_projections(directory)?;

        let camera_controllers = load_camera_controllers(directory)?;

        let clears = load_clears(directory)?;

        validate_callback_rows(
            &callback_order,
            &calls,
            &queue,
            &materials,
            &projections,
            &camera_controllers,
            &clears,
            &uv,
            &lights,
        )?;
        let [clear_config]: [ClearInput; 1] = clears.try_into().map_err(|rows: Vec<ClearInput>| {
            contract(format!(
                "clear-inputs.tsv: shared scene configuration requires one measured reference Clear, found {}",
                rows.len()
            ))
        })?;
        if clear_config.phase != "reference" {
            return Err(contract(
                "clear-inputs.tsv: shared scene configuration requires reference Clear provenance".into(),
            ));
        }
        if callback_order.windows(2).any(|pair| pair[0].sequence > pair[1].sequence) {
            return Err(contract("callback-order.tsv: source events are not sequence ordered".into()));
        }
        if input_phases.len() != calls.len() {
            return Err(contract(format!(
                "callback-order inputs.tsv links {} rows, expected {}",
                input_phases.len(),
                calls.len()
            )));
        }
        let (queue_materials, uv_phases) = link_draw_callbacks(&callback_order, &queue, &materials, &uv)?;
        let (skin_consumer_by_sequence, skin_consumers_by_draw) =
            index_skin_consumers(&calls, &queue, &materials, &queue_materials, &skin_consumers)?;

        let source_capture = load_source_capture(directory)?;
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

#[expect(clippy::too_many_arguments, reason = "each table is checked against its ordered callback rows")]
fn validate_callback_rows(
    callback_order: &[CallbackInput],
    calls: &[SourceInput],
    queue: &[QueueInput],
    materials: &[MaterialInput],
    projections: &[ProjectionInput],
    camera_controllers: &[CameraControllerInput],
    clears: &[ClearInput],
    uv: &[UvInput],
    lights: &[LightInput],
) -> Result<(), SceneError> {
    for callback in callback_order {
        if callback.table_row == 0 {
            return Err(contract(format!("callback-order sequence {}: table rows are one-based", callback.sequence)));
        }
        let source_sequence = match callback.kind {
            CallbackKind::Input => calls.get(callback.table_row - 1).map(|row| (row.sequence, row.phase)),
            CallbackKind::Queue => queue.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase))),
            CallbackKind::Material => materials.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase))),
            CallbackKind::Projection => {
                projections.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase)))
            }
            CallbackKind::CameraController => {
                camera_controllers.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase)))
            }
            CallbackKind::Clear => clears.get(callback.table_row - 1).map(|row| (row.sequence, Some(row.phase))),
            CallbackKind::Uv => (callback.table_row <= uv.len()).then_some((callback.sequence, Some(callback.phase))),
            CallbackKind::Ambient | CallbackKind::Light => {
                (callback.table_row <= lights.len()).then_some((callback.sequence, Some(callback.phase)))
            }
        }
        .ok_or_else(|| {
            contract(format!(
                "callback-order sequence {}: {:?} row {} is out of range",
                callback.sequence, callback.kind, callback.table_row
            ))
        })?;
        if source_sequence.0 != callback.sequence || source_sequence.1 != Some(callback.phase) {
            return Err(contract(format!(
                "callback-order sequence {}: {:?} row {} sequence/phase mismatch",
                callback.sequence, callback.kind, callback.table_row
            )));
        }
    }
    Ok(())
}

fn link_draw_callbacks(
    callback_order: &[CallbackInput],
    queue: &[QueueInput],
    materials: &[MaterialInput],
    uv: &[UvInput],
) -> Result<(Vec<Vec<usize>>, Vec<&'static str>), SceneError> {
    let mut queue_materials = vec![Vec::new(); queue.len()];
    let mut seen_queues = vec![false; queue.len()];
    let mut seen_materials = vec![false; materials.len()];
    let mut uv_phases = vec![None; uv.len()];
    let mut active_queue = None;
    for callback in callback_order {
        match callback.kind {
            CallbackKind::Queue => {
                let index = callback.table_row - 1;
                if seen_queues[index] {
                    return Err(contract(format!(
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
                    contract(format!(
                        "callback-order sequence {}: material row {} has no preceding enqueue",
                        callback.sequence, callback.table_row
                    ))
                })?;
                if queue[queue_index].phase != callback.phase {
                    return Err(contract(format!(
                        "callback-order sequence {}: material row {} crosses the enqueue phase",
                        callback.sequence, callback.table_row
                    )));
                }
                if seen_materials[material_index] {
                    return Err(contract(format!(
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
                    return Err(contract(format!(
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
        return Err(contract("callback-order.tsv: queue, material, or UV rows are not linked exactly once".into()));
    }
    let uv_phases = uv_phases.into_iter().map(Option::unwrap).collect();
    Ok((queue_materials, uv_phases))
}

fn load_source_capture(directory: &Path) -> Result<SourceCapture, SceneError> {
    let metadata_path = directory.join("metadata.json");
    let metadata = std::fs::read_to_string(&metadata_path)
        .map_err(|error| contract(format!("{}: {error}", metadata_path.display())))?;
    let observation_path = metadata_string(&metadata, "source_observation")?;
    let metadata_sha = metadata_string(&metadata, "source_observation_sha256")?;
    let receipt_path = directory.join("capture.sha256");
    let sha256 = std::fs::read_to_string(&receipt_path)
        .map_err(|error| contract(format!("{}: {error}", receipt_path.display())))?
        .trim()
        .to_owned();
    if sha256.len() != SHA256_HEX_LEN
        || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        || sha256 != metadata_sha
    {
        return Err(contract("capture.sha256: invalid or inconsistent source observation hash".into()));
    }
    let source_capture = SourceCapture { observation_path, sha256 };
    Ok(source_capture)
}
