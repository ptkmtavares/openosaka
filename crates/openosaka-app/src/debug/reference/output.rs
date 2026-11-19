use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

use openosaka_render::PresentedFrame;
use openosaka_scene::scene::PreparedScene;
use winit::dpi::PhysicalSize;

use super::{RERENDERS_PER_PHASE, Sample};

pub(super) struct CaptureOutput {
    pub(super) directory: PathBuf,
    pub(super) frames: Option<BufWriter<File>>,
    pub(super) pending_frames: Vec<FrameRecord>,
}

impl CaptureOutput {
    pub(super) fn new(directory: PathBuf) -> Self {
        Self { directory, frames: None, pending_frames: Vec::new() }
    }

    pub(super) fn record_frame(&mut self, frame: FrameRecord) -> io::Result<()> {
        if let Some(frames) = &mut self.frames {
            write_frame_record(frames, &frame)?;
            frames.flush()
        } else {
            self.pending_frames.push(frame);
            Ok(())
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one argument per recorded field of the phase record; the caller builds each from separate state"
    )]
    pub(super) fn write_phase(
        &mut self,
        sample: Sample,
        source_observation_path: &str,
        source_capture_sha256: &str,
        phase: &str,
        scene: &PreparedScene<'_, '_>,
        rgba: &[u8],
        frame: &mut FrameRecord,
        native_display: &str,
        actual_backend: &str,
        device_name: &str,
        backend_preference: &str,
    ) -> io::Result<()> {
        if self.frames.is_none() {
            fs::create_dir(&self.directory).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("creating capture directory {}: {error}", self.directory.display()),
                )
            })?;
            let (source_width, source_height) = sample.source_extent();
            let (width, height) = sample.extent();
            let capture_info = format!(
                "sample={}\n\
                 classification={}\n\
                 source_fixture=$OPENOSAKA_RUNTIME/{}\n\
                 source_observation_path={}\n\
                 source_observation_sha256={}\n\
                 source_extent={}x{}\n\
                 native_client_extent={}x{}\n\
                 native_display_handle={}\n\
                 backend_preference={}\n\
                 actual_renderer_backend={}\n\
                 renderer_device={}\n\
                 rerenders_per_phase={}\n\
                 readbacks_per_phase=2\n\
                 frozen_snapshot_repeats=1,3\n\
                 marker_phase_role={}\n\
                 reference_phase_role={}\n\
                 readback_source=owned offscreen source target shared with the UNORM present-copy path; not a compositor screenshot or released swapchain image\n\
                 source_comparands=not loaded as generation inputs\n",
                sample.name(),
                sample.classification(),
                sample.fixture_subdir(),
                tsv_value(source_observation_path),
                source_capture_sha256,
                source_width,
                source_height,
                width,
                height,
                tsv_value(native_display),
                backend_preference,
                tsv_value(actual_backend),
                tsv_value(device_name),
                RERENDERS_PER_PHASE,
                sample.marker_phase_role(),
                sample.reference_phase_role(),
            );
            write_new(&self.directory.join("capture-info.txt"), capture_info.as_bytes())?;
            let frame_file = OpenOptions::new().write(true).create_new(true).open(self.directory.join("frames.tsv"))?;
            let mut frames = BufWriter::new(frame_file);
            writeln!(
                frames,
                "frame\tphase\trepeat\tsubmitted\tpresented\tframe_width\tframe_height\twindow_width\twindow_height\tskipped_zero_extent\tnative_display\tactual_backend\tdevice\trgba_file\tppm_file"
            )?;
            for pending in &self.pending_frames {
                write_frame_record(&mut frames, pending)?;
            }
            frames.flush()?;
            self.pending_frames.clear();
            self.frames = Some(frames);
        }

        let suffix = if frame.repeat == 1 { "-first" } else { "" };
        let rgba_name = format!("{phase}{suffix}.rgba");
        let ppm_name = format!("{phase}{suffix}.ppm");
        let (draws, lights) = draw_metadata(scene);
        write_new(&self.directory.join(format!("draws-{phase}{suffix}.tsv")), &draws)?;
        write_new(&self.directory.join(format!("lights-{phase}{suffix}.tsv")), &lights)?;
        write_new(&self.directory.join(&rgba_name), rgba)?;
        crate::ppm::write_ppm(&self.directory.join(&ppm_name), frame.width, frame.height, rgba)?;
        frame.rgba_file = Some(rgba_name);
        frame.ppm_file = Some(ppm_name);
        let frames = self.frames.as_mut().ok_or_else(|| io::Error::other("capture frame log was not initialized"))?;
        write_frame_record(frames, frame)?;
        frames.flush()
    }
}

pub(super) struct FrameRecord {
    pub(super) frame: usize,
    pub(super) phase: &'static str,
    pub(super) repeat: u32,
    pub(super) submitted: bool,
    pub(super) presented: bool,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) window_width: u32,
    pub(super) window_height: u32,
    pub(super) skipped_zero_extent: bool,
    pub(super) native_display: &'static str,
    pub(super) actual_backend: String,
    pub(super) device_name: String,
    pub(super) rgba_file: Option<String>,
    pub(super) ppm_file: Option<String>,
}

impl FrameRecord {
    #[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
    pub(super) fn new(
        frame_index: usize,
        phase: &'static str,
        repeat: u32,
        frame: PresentedFrame,
        window_size: PhysicalSize<u32>,
        native_display: &'static str,
        actual_backend: &str,
        device_name: &str,
    ) -> Self {
        Self {
            frame: frame_index,
            phase,
            repeat,
            submitted: frame.submitted,
            presented: frame.presented,
            width: frame.width,
            height: frame.height,
            window_width: window_size.width,
            window_height: window_size.height,
            skipped_zero_extent: frame.skipped_zero_extent,
            native_display,
            actual_backend: actual_backend.to_owned(),
            device_name: device_name.to_owned(),
            rgba_file: None,
            ppm_file: None,
        }
    }
}

pub(super) fn write_frame_record(writer: &mut impl Write, frame: &FrameRecord) -> io::Result<()> {
    writeln!(
        writer,
        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        frame.frame,
        frame.phase,
        frame.repeat,
        frame.submitted,
        frame.presented,
        frame.width,
        frame.height,
        frame.window_width,
        frame.window_height,
        frame.skipped_zero_extent,
        frame.native_display,
        tsv_value(&frame.actual_backend),
        tsv_value(&frame.device_name),
        frame.rgba_file.as_deref().unwrap_or(""),
        frame.ppm_file.as_deref().unwrap_or("")
    )
}

pub(super) fn draw_metadata(scene: &PreparedScene<'_, '_>) -> (Vec<u8>, Vec<u8>) {
    let mut draws = Vec::new();
    let _ = writeln!(draws, "# CPU-generated source draw metadata; comparison-only values are not loaded");
    let _ = writeln!(draws, "phase\t{:?}", scene.phase);
    let _ = writeln!(draws, "revision\t{}", scene.revision);
    let _ = writeln!(draws, "camera\t{:?}", scene.camera);
    let _ = writeln!(draws, "projection_rows\t{:?}", scene.projection_rows);
    let _ = writeln!(draws, "pv_rows\t{:?}", scene.pv_rows);
    let _ = writeln!(draws, "ambient\t{:?}", scene.ambient);
    let _ = writeln!(draws, "clear_rgba\t{:?}", scene.clear_rgba);
    let _ = writeln!(draws, "clear_depth\t{}", scene.clear_depth);
    let cloth_vertices = scene.cloth.as_ref().map_or(0, |cloth| cloth.output_vertices().len());
    let _ = writeln!(draws, "cloth_output_bytes\t{cloth_vertices}");
    let _ = writeln!(
        draws,
        "draw_index\tqueue_sequence\tmaterial_sequence\tcontext_slot\tpass\tbucket\tmesh_name\ttransform_name\tasset_index\tmesh_index\tsubmesh_index\tgeometry_index\tmaterial_index\tindex_stream_index\tshader_family\tprimitive_type\tindex_count\tprimitive_count\tfirst_index\tdepth_write\ttexture_resource_name\ttexture_frame\ttexture_frame_id\tmatrix_register_base\tpalette_row_start\tpalette_row_end\tmaterial_rgba\tmaterial_extra\tsource_flags\tlight_index\tobject_light_position\tuv_rows\tworld\tmatrix_rows\tvertex_source"
    );
    for (index, draw) in scene.draws.iter().enumerate() {
        let _ = write!(draws, "{index}");
        let _ = write!(
            draws,
            "\t{}\t{}\t{}\t{:?}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:?}",
            draw.queue_sequence,
            draw.material_sequence,
            draw.context_slot,
            draw.pass,
            draw.bucket,
            tsv_value(draw.source_mesh_name),
            tsv_value(draw.source_transform_name),
            draw.asset_index,
            draw.mesh_index,
            draw.submesh_index,
            draw.geometry_index,
            draw.material_index,
            0, // index_stream_index: content geometries carry one index stream.
            draw.shader_family,
        );
        let _ = write!(
            draws,
            "\t{:?}\t{}\t{}\t{}\t{}\t{:?}\t{}\t{}\t{}\t{}\t{}",
            draw.primitive_type,
            draw.index_count,
            draw.primitive_count,
            draw.first_index,
            draw.depth_write,
            draw.texture_resource_name,
            draw.texture_frame,
            draw.texture_frame_id,
            draw.matrix_register_base,
            draw.palette_rows.start,
            draw.palette_rows.end,
        );
        let _ = write!(
            draws,
            "\t{:?}\t{:?}\t{:?}\t{}\t{:?}\t{:?}\t{:?}\t{:?}\t{:?}",
            draw.material_rgba,
            draw.material_extra,
            draw.source_flags,
            draw.light_index,
            draw.object_light_position,
            draw.uv_rows,
            draw.world,
            draw.matrix_rows,
            draw.vertex_source,
        );
        let _ = writeln!(draws);
    }

    let mut lights = Vec::new();
    let _ = writeln!(lights, "# CPU-generated source light metadata");
    let _ = writeln!(lights, "light_index\tsequence\ttransform_name\trgba\tworld_position\tview_position");
    for (index, light) in scene.lights.iter().enumerate() {
        let _ = writeln!(
            lights,
            "{index}\t{}\t{}\t{:?}\t{:?}\t{:?}",
            light.sequence,
            tsv_value(light.source_transform_name),
            light.rgba,
            light.world_position,
            light.view_position,
        );
    }
    (draws, lights)
}

pub(super) fn tsv_value(value: &str) -> String {
    value
        .chars()
        .map(|character| match character {
            '\t' | '\r' | '\n' => ' ',
            other => other,
        })
        .collect()
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)
}
