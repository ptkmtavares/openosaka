//! Parsing the source fixture tables for reference replay.
use super::{
    CallbackInput, CallbackKind, CameraControllerInput, ClearInput, HashMap, InstanceInput, LightInput, MaterialInput,
    Path, ProjectionInput, ProjectionScalar, QueueInput, RenderGateInput, SceneError, SkinConsumerInput, SourceInput,
    UvInput, contract, parse_float_array, parse_phase, parse_source_address, parse_value, read_tsv,
};

pub(super) fn load_instances(directory: &Path) -> Result<Vec<InstanceInput>, SceneError> {
    let instances = read_tsv(directory, "instance-inputs.tsv", Some(4))?
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let context = format!("instance-inputs.tsv:{}", index + 1);
            let attach_model_roots = match row[3].as_str() {
                "0" => false,
                "1" => true,
                _ => {
                    return Err(contract(format!("{context}: invalid root attachment flag {}", row[3])));
                }
            };
            Ok(InstanceInput {
                asset: row[0].clone(),
                name: row[1].clone(),
                scalars: parse_float_array(&row[2], &context)?,
                attach_model_roots,
            })
        })
        .collect::<Result<Vec<_>, SceneError>>()?;
    Ok(instances)
}

pub(super) fn load_render_gates(directory: &Path) -> Result<Vec<RenderGateInput>, SceneError> {
    let render_gates = read_tsv(directory, "render-gate-inputs.tsv", Some(3))?
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let context = format!("render-gate-inputs.tsv:{}", index + 1);
            let value = f32::from_bits(parse_value(&row[2], &context)?);
            if !value.is_finite() {
                return Err(contract(format!("{context}: non-finite source owner scalar")));
            }
            Ok(RenderGateInput { asset: row[0].clone(), node: row[1].clone(), value })
        })
        .collect::<Result<Vec<_>, SceneError>>()?;
    Ok(render_gates)
}

pub(super) fn load_queue(directory: &Path) -> Result<Vec<QueueInput>, SceneError> {
    let queue = read_tsv(directory, "queue-inputs.tsv", Some(10))?
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let context = format!("queue-inputs.tsv:{}", index + 1);
            let bucket_count: usize = parse_value(&row[8], &context)?;
            let far = f32::from_bits(parse_value(&row[7], &context)?);
            if bucket_count == 0 || !far.is_finite() || far <= 0.0 {
                return Err(contract(format!("{context}: invalid source far/bucket count")));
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
    Ok(queue)
}

pub(super) fn load_lights(directory: &Path) -> Result<Vec<LightInput>, SceneError> {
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
    Ok(lights)
}

pub(super) fn load_environment_scalars(directory: &Path) -> Result<Vec<(String, String, [f32; 9])>, SceneError> {
    let environment_scalars = read_tsv(directory, "environment-scalar-inputs.tsv", Some(3))?
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let context = format!("environment-scalar-inputs.tsv:{}", index + 1);
            let scalars = parse_float_array(&row[2], &context)?;
            Ok((row[0].clone(), row[1].clone(), scalars))
        })
        .collect::<Result<Vec<_>, SceneError>>()?;
    Ok(environment_scalars)
}

pub(super) fn load_materials(directory: &Path) -> Result<Vec<MaterialInput>, SceneError> {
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
                        .map_err(|_| contract(format!("{context}: flag60 exceeds one byte")))?,
                    u8::try_from(parse_value::<u32>(&row[7], &context)?)
                        .map_err(|_| contract(format!("{context}: flag61 exceeds one byte")))?,
                    u8::try_from(parse_value::<u32>(&row[8], &context)?)
                        .map_err(|_| contract(format!("{context}: geometry41 exceeds one byte")))?,
                ],
            })
        })
        .collect::<Result<Vec<_>, SceneError>>()?;
    Ok(materials)
}

pub(super) fn load_skin_consumers(directory: &Path) -> Result<Vec<SkinConsumerInput>, SceneError> {
    let profile = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| contract("source fixture directory has no UTF-8 profile name".into()))?;
    if !matches!(profile, "queue-v34" | "queue-v35") {
        return Err(contract(format!("unsupported source queue fixture profile {profile:?}")));
    }
    let skin_consumers = read_tsv(directory, "skin-consumer-inputs.tsv", Some(17))?
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let context = format!("skin-consumer-inputs.tsv:{}", index + 1);
            if row[0] != profile {
                return Err(contract(format!(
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
    Ok(skin_consumers)
}

pub(super) fn load_uv(directory: &Path) -> Result<Vec<UvInput>, SceneError> {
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
    Ok(uv)
}

pub(super) fn load_projections(directory: &Path) -> Result<Vec<ProjectionInput>, SceneError> {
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
            return Err(contract(format!(
                "projection-inputs.tsv sequence {}: invalid source-owned projection scalar",
                projection.sequence
            )));
        }
    }
    Ok(projections)
}

pub(super) fn load_camera_controllers(directory: &Path) -> Result<Vec<CameraControllerInput>, SceneError> {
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
            return Err(contract(format!(
                "camera-controller-inputs sequence {}: invalid source scalar state",
                input.sequence
            )));
        }
    }
    Ok(camera_controllers)
}

pub(super) fn load_clears(directory: &Path) -> Result<Vec<ClearInput>, SceneError> {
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
            return Err(contract(format!("clear-inputs sequence {}: non-finite source depth", clear.sequence)));
        }
    }
    Ok(clears)
}

pub(super) fn load_callback_order(directory: &Path) -> Result<Vec<CallbackInput>, SceneError> {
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
                        return Err(contract(format!(
                            "callback-order sequence {}: unsupported source callback kind {other:?}",
                            row[0]
                        )));
                    }
                },
                table_row: parse_value(&row[3], "callback-order table row")?,
            })
        })
        .collect::<Result<Vec<_>, SceneError>>()?;
    Ok(callback_order)
}

pub(super) fn load_calls(
    directory: &Path,
    input_phases: &HashMap<usize, &'static str>,
) -> Result<Vec<SourceInput>, SceneError> {
    let raw_calls = read_tsv(directory, "inputs.tsv", None)?;
    let calls = raw_calls
        .into_iter()
        .enumerate()
        .map(|(index, fields)| {
            if fields.len() < 2 {
                return Err(contract(format!("inputs.tsv:{}: expected kind and sequence", index + 1)));
            }
            let kind = fields[0].clone();
            let sequence = parse_value(&fields[1], &format!("inputs.tsv:{} sequence", index + 1))?;
            Ok(SourceInput { sequence, kind, fields, phase: input_phases.get(&(index + 1)).copied() })
        })
        .collect::<Result<Vec<_>, SceneError>>()?;
    Ok(calls)
}
