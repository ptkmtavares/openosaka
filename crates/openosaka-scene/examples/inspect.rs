//! Dumps the geometry of the selected models into a new directory (`inspect CONTENT_DIRECTORY NEW_OUTPUT_DIRECTORY`).
#![expect(clippy::print_stdout, reason = "an example binary: stdout is its report")]
use openosaka_content::ContentStore;
use openosaka_rules::Ruleset;
use openosaka_scene::{Catalog, scene::SceneAssets};
use std::{io::Write, path::PathBuf};

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let content = PathBuf::from(args.next().ok_or("usage: inspect CONTENT_DIRECTORY NEW_OUTPUT_DIRECTORY")?);
    let output = PathBuf::from(args.next().ok_or("missing new output directory")?);
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    std::fs::create_dir(&output)?;
    let store = ContentStore::open(&content)?;
    let catalog = Catalog::of(Ruleset::builtin());
    let scene = SceneAssets::resolve(&store, &catalog, catalog.selected_models())?;
    let smoke = SceneAssets::resolve(&store, &catalog, &["SMOKE"])?;
    if smoke.assets[0].model.geometries.len() != 1 {
        return Err("SMOKE must have one geometry".into());
    }
    let mut spans = std::fs::File::create_new(output.join("geometry.tsv"))?;
    for asset in &scene.assets {
        println!(
            "MODEL {} geometries={} materials={} meshes={} transforms={} nodes={} resources={}",
            asset.name,
            asset.model.geometries.len(),
            asset.model.materials.len(),
            asset.model.meshes.len(),
            asset.model.transforms.len(),
            asset.model.nodes.len(),
            asset.resources.len()
        );
        for geometry in &asset.model.geometries {
            let vertex_file = format!("{}--{}.vertices", asset.name, geometry.name);
            std::fs::File::create_new(output.join(&vertex_file))?.write_all(&geometry.vertex_bytes)?;
            let index_file = format!("{}--{}--0.indices", asset.name, geometry.name);
            std::fs::File::create_new(output.join(&index_file))?.write_all(&geometry.index_bytes)?;
            writeln!(
                spans,
                "{}\t{}\t{}\t{}\t0\t{}\t{}\t{}",
                asset.name,
                geometry.name,
                geometry.vertex_count,
                geometry.stride,
                geometry.index_count,
                vertex_file,
                index_file
            )?;
        }
    }
    let mut texture_count = 0;
    let mut pixel_count = 0usize;
    let mut manifest = std::fs::File::create_new(output.join("pixels.tsv"))?;
    for name in store.list_prefix("textures/") {
        let texture = store.load_texture(name)?;
        let filename = format!("{}.rgba", name.replace('/', "_"));
        let rgba = texture.base_rgba();
        std::fs::File::create_new(output.join(&filename))?.write_all(rgba)?;
        writeln!(manifest, "{name}\t{}\t{}\t{filename}", texture.width, texture.height)?;
        texture_count += 1;
        pixel_count += rgba.len() / 4;
    }
    let mut groups = 0;
    let mut tracks = 0;
    for name in store.list_prefix("anims/") {
        let group = store.load_anim(name)?;
        groups += 1;
        tracks += group.tracks.len();
    }
    println!("SCENE models={} resolved_texture_images={}", scene.assets.len(), scene.textures.len());
    println!(
        "SMOKE geometries={} resolved_texture_images={}",
        smoke.assets[0].model.geometries.len(),
        smoke.textures.len()
    );
    println!("textures={texture_count} pixels={pixel_count}; clip groups={groups} tracks={tracks}");
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        eprintln!("asset inspection failed: {error}");
        std::process::exit(1);
    }
}
