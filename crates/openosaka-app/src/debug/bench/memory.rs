//! `debug bench --memory`: where the memory of a loaded game goes, phase by phase.
//!
//! A [`Phases`] takes a reading at each step of loading: the heap the run has added ([`allocation::live_bytes`]), the
//! resident set of the process split by what backs it ([`Resident`]), what the GPU allocator holds (with `--render`, on
//! a backend that reports it) and the time since the previous reading. With `--render` the offscreen renderer is dropped
//! and built again once, which is what the wallpaper does when it frees its GPU memory and resumes: that is the load
//! time of a context rebuild. [`scene`] adds what the scene holds, counted from its assets: the encoded images, the
//! pixels a texture decodes to and the CPU copy of the geometry.

use std::time::Instant;

use openosaka_runtime::session::{Session, SessionError};
use openosaka_scene::scene::SceneAssets;
use serde_json::{Value, json};

use super::render::Renderer;
use crate::debug::{
    allocation,
    power::{Resident, resident_memory},
};

/// Bytes in a mebibyte.
const MIB: f64 = 1024.0 * 1024.0;
/// Bytes per texel of the RGBA8 format textures decode to.
const RGBA8_BYTES: u64 = 4;

/// What the GPU allocator held at a phase: `(allocated, reserved)` bytes.
pub(super) type GpuBytes = (u64, u64);

/// Formats allocated and reserved GPU memory in MiB.
fn gpu_text(gpu: Option<GpuBytes>) -> String {
    gpu.map_or_else(|| "n/a".to_owned(), |(used, held)| format!("{:.1} ({:.1})", used as f64 / MIB, held as f64 / MIB))
}

/// One reading.
#[derive(Debug, Clone, Copy)]
struct Phase {
    name: &'static str,
    /// Seconds since the previous reading, or since [`Phases::restart`].
    seconds: f64,
    /// The heap the run has added; negative when it freed more than it allocated since counting began.
    heap_bytes: i64,
    resident: Option<Resident>,
    gpu: Option<GpuBytes>,
}

/// The readings of one run, in order.
pub(super) struct Phases {
    last: Instant,
    rows: Vec<Phase>,
    /// The scene's textures on the GPU, `(textures, of them BC7, bytes)`, once a renderer drew them.
    textures: Option<(usize, usize, u64)>,
    /// The renderer dropped and built again, `(the reading after the drop, the reading after the rebuild)` of each time.
    cycles: Vec<(Phase, Phase)>,
    /// The menu released and opened again, `(the reading after the release, the reading after its first frame)` of each time.
    menu_cycles: Vec<(Phase, Phase)>,
    /// The reading after the latest release of the menu, until the reopening pairs with it.
    menu_released: Option<Phase>,
}

impl Phases {
    /// Starts the clock and takes the first reading, `process start`.
    pub(super) fn new() -> Self {
        let mut phases = Self {
            last: Instant::now(),
            rows: Vec::new(),
            textures: None,
            cycles: Vec::new(),
            menu_cycles: Vec::new(),
            menu_released: None,
        };
        phases.mark("process start", None);
        phases
    }

    /// Starts the clock of the next reading now: what ran since the previous one is left out of it.
    pub(super) fn restart(&mut self) {
        self.last = Instant::now();
    }

    /// Takes a reading named `name`; `gpu` is what the GPU allocator holds when a renderer exists.
    pub(super) fn mark(&mut self, name: &'static str, gpu: Option<GpuBytes>) {
        let phase = self.take(name, gpu);
        self.rows.push(phase);
    }

    /// A reading named `name`, which restarts the clock but is not one of the table's rows.
    fn take(&mut self, name: &'static str, gpu: Option<GpuBytes>) -> Phase {
        let seconds = self.last.elapsed().as_secs_f64();
        let phase = Phase { name, seconds, heap_bytes: allocation::live_bytes(), resident: resident_memory(), gpu };
        self.last = Instant::now();
        phase
    }

    /// The readings as JSON.
    pub(super) fn value(&self) -> Value {
        Value::Array(
            self.rows
                .iter()
                .map(|row| {
                    json!({
                        "phase": row.name,
                        "seconds": row.seconds,
                        "heap_bytes": row.heap_bytes,
                        "rss_kib": row.resident.map(|resident| resident.total_kib),
                        "rss_anon_kib": row.resident.map(|resident| resident.anon_kib),
                        "rss_file_kib": row.resident.map(|resident| resident.file_kib),
                        "rss_shmem_kib": row.resident.map(|resident| resident.shmem_kib),
                        "gpu_allocated_bytes": row.gpu.map(|gpu| gpu.0),
                        "gpu_reserved_bytes": row.gpu.map(|gpu| gpu.1),
                    })
                })
                .collect(),
        )
    }

    /// The readings as the table `debug bench --memory` prints.
    pub(super) fn lines(&self) -> Vec<String> {
        let mib_text =
            |value: Option<u64>| value.map_or_else(|| "n/a".to_owned(), |kib| format!("{:.1}", kib as f64 / 1024.0));
        let mut lines = vec![format!(
            "{:<26} {:>9} {:>10} {:>8} {:>8} {:>8} {:>8} {:>17}",
            "phase", "time (ms)", "heap MiB", "RSS MiB", "anon", "file", "shmem", "GPU MiB (of held)"
        )];
        for row in &self.rows {
            let gpu = gpu_text(row.gpu);
            lines.push(format!(
                "{:<26} {:>9.1} {:>10.1} {:>8} {:>8} {:>8} {:>8} {:>17}",
                row.name,
                row.seconds * 1000.0,
                row.heap_bytes as f64 / MIB,
                mib_text(row.resident.map(|resident| resident.total_kib)),
                mib_text(row.resident.map(|resident| resident.anon_kib)),
                mib_text(row.resident.map(|resident| resident.file_kib)),
                mib_text(row.resident.map(|resident| resident.shmem_kib)),
                gpu,
            ));
        }
        if let Some((textures, compressed, bytes)) = self.textures {
            lines.push(format!(
                "gpu textures: {textures} uploaded, {compressed} of them BC7, {:.2} MiB of texel data",
                bytes as f64 / MIB
            ));
        }
        lines.extend(cycle_lines(
            "the renderer dropped and built again",
            ("dropped", "rebuilt", "rebuild ms"),
            &self.cycles,
        ));
        lines.extend(cycle_lines(
            "the menu released and opened again",
            ("released", "reopened", "reopen ms"),
            &self.menu_cycles,
        ));
        lines
    }

    /// The reading after the menu was released, which the next [`Phases::menu_reopened`] pairs with its own.
    pub(super) fn menu_released(&mut self, gpu: Option<GpuBytes>) {
        self.menu_released = Some(self.take("menu released", gpu));
    }

    /// The reading after the menu was opened again and drew its first frame. The first pair is also a row of the table.
    pub(super) fn menu_reopened(&mut self, gpu: Option<GpuBytes>) {
        let reopened = self.take("menu reopened", gpu);
        if let Some(released) = self.menu_released.take() {
            if self.menu_cycles.is_empty() {
                self.rows.extend([released, reopened]);
            }
            self.menu_cycles.push((released, reopened));
        }
    }

    /// The release cycles as JSON; `Null` when the renderer was dropped once or never.
    pub(super) fn cycles_value(&self) -> Value {
        if self.cycles.len() < 2 {
            return Value::Null;
        }
        json!({
            "rss_growth_kib_per_cycle": rss_growth_kib_per_cycle(&self.cycles),
            "cycles": self.cycles.iter().enumerate().map(|(index, (dropped, rebuilt))| json!({
                "cycle": index + 1,
                "dropped_rss_kib": dropped.resident.map(|resident| resident.total_kib),
                "rebuilt_rss_kib": rebuilt.resident.map(|resident| resident.total_kib),
                "rebuilt_rss_anon_kib": rebuilt.resident.map(|resident| resident.anon_kib),
                "drop_seconds": dropped.seconds,
                "rebuild_seconds": rebuilt.seconds,
                "heap_bytes": rebuilt.heap_bytes,
                "gpu_allocated_bytes": rebuilt.gpu.map(|gpu| gpu.0),
                "gpu_reserved_bytes": rebuilt.gpu.map(|gpu| gpu.1),
            })).collect::<Vec<_>>(),
        })
    }

    /// The menu's release cycles as JSON; `Null` when the menu was released once or never.
    pub(super) fn menu_cycles_value(&self) -> Value {
        if self.menu_cycles.len() < 2 {
            return Value::Null;
        }
        json!({
            "rss_growth_kib_per_cycle": rss_growth_kib_per_cycle(&self.menu_cycles),
            "cycles": self.menu_cycles.iter().enumerate().map(|(index, (released, reopened))| json!({
                "cycle": index + 1,
                "released_rss_kib": released.resident.map(|resident| resident.total_kib),
                "reopened_rss_kib": reopened.resident.map(|resident| resident.total_kib),
                "reopened_rss_anon_kib": reopened.resident.map(|resident| resident.anon_kib),
                "release_seconds": released.seconds,
                "reopen_seconds": reopened.seconds,
                "heap_bytes": reopened.heap_bytes,
                "gpu_allocated_bytes": reopened.gpu.map(|gpu| gpu.0),
                "gpu_reserved_bytes": reopened.gpu.map(|gpu| gpu.1),
            })).collect::<Vec<_>>(),
        })
    }

    /// The scene's textures on the GPU as JSON; `Null` without a renderer.
    pub(super) fn textures_value(&self) -> Value {
        match self.textures {
            Some((textures, compressed, bytes)) => {
                json!({ "textures": textures, "bc7": compressed, "bytes": bytes })
            }
            None => Value::Null,
        }
    }
}

/// The table of `cycles`, each a pair of readings (after `columns.0`, after `columns.1`) with the time of the second step
/// under `columns.2`; nothing for fewer than two cycles.
fn cycle_lines(title: &str, columns: (&str, &str, &str), cycles: &[(Phase, Phase)]) -> Vec<String> {
    if cycles.len() < 2 {
        return Vec::new();
    }
    let mib_text =
        |value: Option<u64>| value.map_or_else(|| "n/a".to_owned(), |kib| format!("{:.1}", kib as f64 / 1024.0));
    let mut lines = vec![
        format!("{title} {} times (RSS MiB after the first step and after the second):", cycles.len()),
        format!(
            "{:>6} {:>9} {:>9} {:>9} {:>10} {:>10} {:>17}",
            "cycle", columns.0, columns.1, "anon", columns.2, "heap MiB", "GPU MiB (of held)"
        ),
    ];
    for (index, (first, second)) in cycles.iter().enumerate() {
        lines.push(format!(
            "{:>6} {:>9} {:>9} {:>9} {:>10.1} {:>10.1} {:>17}",
            index + 1,
            mib_text(first.resident.map(|resident| resident.total_kib)),
            mib_text(second.resident.map(|resident| resident.total_kib)),
            mib_text(second.resident.map(|resident| resident.anon_kib)),
            second.seconds * 1000.0,
            second.heap_bytes as f64 / MIB,
            gpu_text(second.gpu),
        ));
    }
    if let Some(slope) = rss_growth_kib_per_cycle(cycles) {
        lines.push(format!("RSS after the second step grows {slope:.1} KiB per cycle (least squares, cycle 2 on)"));
    } else if cycles.len() < 4 {
        lines.push("RSS growth slope needs at least 4 cycles".to_owned());
    }
    lines
}

/// The slope of the resident set after the second step of each cycle, in KiB per cycle, from the second cycle on (the
/// first one still warms the allocator's pools); `None` with fewer than four cycles or no `/proc`.
fn rss_growth_kib_per_cycle(cycles: &[(Phase, Phase)]) -> Option<f64> {
    let points: Vec<(f64, f64)> = cycles
        .iter()
        .enumerate()
        .skip(1)
        .map(|(index, (_, second))| second.resident.map(|resident| (index as f64, resident.total_kib as f64)))
        .collect::<Option<_>>()?;
    if points.len() < 3 {
        return None;
    }
    let count = points.len() as f64;
    let (mean_x, mean_y) = points.iter().fold((0.0, 0.0), |(x, y), point| (x + point.0 / count, y + point.1 / count));
    let covariance: f64 = points.iter().map(|point| (point.0 - mean_x) * (point.1 - mean_y)).sum();
    let variance: f64 = points.iter().map(|point| (point.0 - mean_x).powi(2)).sum();
    Some(covariance / variance)
}

/// What a scene holds in CPU memory and would hold on the GPU, counted from its assets.
pub(super) fn scene(assets: &SceneAssets) -> Value {
    let (mut encoded, mut held, mut level0, mut chain, mut ui) = (0u64, 0u64, 0u64, 0u64, 0usize);
    for texture in &assets.textures {
        let image = &texture.image;
        encoded += image.encoded_len();
        held += image.held_len();
        let (mut width, mut height) = (u64::from(image.width), u64::from(image.height));
        level0 += width * height * RGBA8_BYTES;
        loop {
            chain += width * height * RGBA8_BYTES;
            if width == 1 && height == 1 {
                break;
            }
            (width, height) = ((width / 2).max(1), (height / 2).max(1));
        }
        ui += usize::from(texture.ui);
    }
    let (mut vertex, mut index, mut geometries) = (0u64, 0u64, 0usize);
    for asset in &assets.assets {
        for geometry in &asset.model.geometries {
            vertex += geometry.vertex_bytes.len() as u64;
            index += geometry.index_bytes.len() as u64;
            geometries += 1;
        }
    }
    json!({
        "textures": assets.textures.len(),
        "ui_textures": ui,
        "encoded_ktx2_bytes": encoded,
        "held_ktx2_bytes": held,
        "rgba8_level0_bytes": level0,
        "rgba8_chain_bytes": chain,
        "models": assets.assets.len(),
        "geometries": geometries,
        "cpu_vertex_bytes": vertex,
        "cpu_index_bytes": index,
    })
}

/// The few lines that say what [`scene`] counted.
pub(super) fn scene_lines(scene: &Value) -> Vec<String> {
    let mib = |key: &str| scene[key].as_u64().unwrap_or(0) as f64 / MIB;
    vec![
        format!(
            "scene: {} textures ({} of them interface): {:.2} MiB of KTX2 on disk, {:.2} MiB of it held in memory; \
             {:.2} MiB as RGBA8 at level 0 ({:.2} MiB with every mip level)",
            scene["textures"],
            scene["ui_textures"],
            mib("encoded_ktx2_bytes"),
            mib("held_ktx2_bytes"),
            mib("rgba8_level0_bytes"),
            mib("rgba8_chain_bytes"),
        ),
        format!(
            "scene: {} models, {} geometries: {:.2} MiB of vertices and {:.2} MiB of indices kept on the CPU",
            scene["models"],
            scene["geometries"],
            mib("cpu_vertex_bytes"),
            mib("cpu_index_bytes"),
        ),
    ]
}

/// Builds the offscreen renderer with a reading after each step, drops it and builds it again: the first load of the GPU
/// resources and the rebuild after they were freed. Both draw the world's current frame and wait for the GPU; the
/// renderer returned is the rebuilt one, warm. With `cycles` above one the drop and the rebuild are repeated that many
/// times in all, one reading each, to see whether the resident set keeps growing (what a wallpaper that releases its GPU
/// on every pause would do).
pub(super) fn load_renderer(
    phases: &mut Phases,
    session: &mut Session<'_>,
    make: &dyn Fn() -> Result<Renderer, SessionError>,
    cycles: u32,
) -> Result<Renderer, SessionError> {
    phases.restart();
    let shown = session.frame()?;
    let mut renderer = make()?;
    phases.mark("gpu context created", renderer.gpu_bytes());
    renderer.draw(session.assets(), &shown.scene, None, None)?;
    renderer.settle()?;
    phases.mark("scene uploaded", renderer.gpu_bytes());
    phases.textures = renderer.scene_textures();
    for cycle in 1..=cycles.max(1) {
        release(renderer);
        let dropped = phases.take("gpu context released", None);
        renderer = make()?;
        renderer.draw(session.assets(), &shown.scene, None, None)?;
        renderer.settle()?;
        let rebuilt = phases.take("gpu context rebuilt", renderer.gpu_bytes());
        if cycle == 1 {
            phases.rows.extend([dropped, rebuilt]);
        }
        phases.cycles.push((dropped, rebuilt));
    }
    Ok(renderer)
}

/// Frees `renderer`, its GPU context with it, before the caller builds the next one (`drop` is a Clippy error in the
/// build without the window, where a renderer has no destructor).
fn release(_renderer: Renderer) {}
