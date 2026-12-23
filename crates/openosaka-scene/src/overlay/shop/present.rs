//! The shop overlay as the autonomous scene presents it: installing the overlay, applying its clips and preparing its draws
//! for one pass.
use super::draw::{push_balloon, push_mesh_draws, uv_channels_into};
use super::stage::{
    item_pieces_into, item_world, overlay_light, overlay_projection, overlay_view, pose_locals_into, translation,
    wheel_transform,
};
use super::{
    ALWAYS_HIDDEN_NODES, AutonomousScene, CLOTH_SHADOW_NODE, CLOTH_SPRITE_NODE, CandidateDisplay, DIAL_WHEELS,
    ITEM_NUMERATOR, ITEM_PLATE_NODE, MONEY_BOX_NODE, Mat4, NodeReference, OverlayCamera, PreparedDraw, PreparedLight,
    SceneError, ShaderFamily, ShopFrame, ShopOverlay, ShopWorkspace, UiKind, math, shader_rows,
};
use crate::error::contract;
use crate::scene::BlendQueueId;
use crate::{PreparedCard, ShopCardFace};
use openosaka_content::contract::{CARD_TEXTURE, HANDLING_SUFFIX};

/// Asset indices of the shop's models.
struct ShopAssets {
    tv: usize,
    animate: usize,
    dial: usize,
    osaka: usize,
}

impl<'source> AutonomousScene<'source> {
    /// Installs the shop presentation for the next pass; `None` hides the overlay (shop closed).
    pub fn set_shop(&mut self, overlay: Option<ShopOverlay<'source>>) -> Result<(), SceneError> {
        match (self.overlays.shop.as_mut(), overlay) {
            (Some(shop), overlay) => {
                shop.overlay = overlay;
                Ok(())
            }
            (None, None) => Ok(()),
            (None, Some(_)) => Err(contract("shop overlay requires the TV models and HGA clips".into())),
        }
    }

    /// The queue retains callback-one transforms, but `00473310` rewrites the balloon VB at each
    /// active callback. Refresh just its consumed vertex bytes from the final callback's live camera.
    pub fn refresh_shop_balloon(
        &mut self,
        presentation: &mut super::PreparedScene<'_, 'source>,
    ) -> Result<(), SceneError> {
        let Some(overlay) = self.overlays.shop.as_ref().and_then(|shop| shop.overlay.as_ref()) else { return Ok(()) };
        if overlay.updates == 0 {
            return Ok(());
        }
        let Some(index) = presentation.draws.iter().position(|draw| draw.source_transform_name == "TvBalloon") else {
            return Ok(());
        };
        let draw = &mut presentation.draws.make_mut()[index];
        self.camera.set()?;
        let camera = self.camera.provider_matrices()?;
        draw.balloon_tip =
            Some(overlay.projected_balloon_tip(self.catalog, &math::multiply(&camera.view, &camera.projection)));
        refresh_balloon_ui(presentation, overlay.updates, camera);
        Ok(())
    }

    /// Applies the ending clip for ending offers and the opening pose of normal offers; otherwise uses the normal clip.
    /// The sale board runs on its unlagged clock.
    pub(crate) fn apply_shop_clips(&mut self) -> Result<(), SceneError> {
        let Some(shop) = self.overlays.shop.as_ref() else { return Ok(()) };
        let Some(overlay) = shop.overlay.as_ref() else { return Ok(()) };
        if overlay.ending_offer {
            shop.ending.apply_group(&mut self.pose, self.catalog.ending_group(), overlay.tv_query)?;
        } else if overlay.updates == 0 {
            shop.ending.apply_group(&mut self.pose, self.catalog.ending_group(), 0.0)?;
        } else {
            shop.tv.apply_group(&mut self.pose, self.catalog.tv_group(), overlay.tv_query)?;
        }
        if let CandidateDisplay::Item(model) = overlay.display {
            // The item's `*HANDLE` clip at its first hold (cursor 0): the captured shop frame is inside the hold
            // (`lightSaberHandling` translation and rotation are zero before frame 170; `ha` scale is 0.154287).
            if let Some((_, group_name, clip)) = shop.items.iter().find(|(name, _, _)| *name == model) {
                clip.apply_supported_group(&mut self.pose, group_name, 0.0)?;
            }
        }
        shop.animate.apply_supported_group(&mut self.pose, self.catalog.animate_group(), overlay.animate_query)
    }

    /// World matrix of a scene node under `root`, or `None` when the node is gated off.
    pub(crate) fn node_world(
        &mut self,
        asset: usize,
        scene_index: usize,
        root: &Mat4,
        epoch: u64,
    ) -> Result<Option<Mat4>, SceneError> {
        let node = self.pose.node_for_scene_node(asset, scene_index)?;
        if !self.pose.render_enabled(node)? {
            return Ok(None);
        }
        let global = self.pose.global_at(node, epoch)?;
        Ok(Some(math::multiply(&global, root)))
    }

    /// Overlay draws for this pass, in source order and then sorted by depth as the original does:
    /// ZWrite-on draws by descending world z, then ZWrite-off planes by ascending z (stable). The draws and the skin
    /// palettes are left in the shop's [`ShopWorkspace`], which the caller drains.
    pub(crate) fn shop_frame(
        &mut self,
        main_light: &PreparedLight<'source>,
    ) -> Result<Option<ShopFrame<'source>>, SceneError> {
        let Some(shop) = self.overlays.shop.as_mut() else { return Ok(None) };
        let Some(overlay) = shop.overlay else { return Ok(None) };
        // The workspace leaves the shop for the pass, so that the pass can use the scene as a whole, and goes back
        // whatever the outcome.
        let mut work = std::mem::take(&mut shop.work);
        let assets = ShopAssets {
            tv: shop.tv_asset,
            animate: shop.animate_asset,
            dial: shop.dial_asset,
            osaka: shop.osaka_asset,
        };
        let sampled =
            shop.animate.texture_channels_into(self.catalog.animate_group(), overlay.animate_query, &mut work.samples);
        let frame = sampled.and_then(|()| self.shop_frame_in(main_light, &overlay, assets, &mut work));
        if let Some(shop) = self.overlays.shop.as_mut() {
            shop.work = work;
        }
        frame.map(Some)
    }

    /// [`shop_frame`](Self::shop_frame) for `overlay` in `work`, with the texture channels of the sale board already
    /// sampled; `shop_assets` holds the asset indices of the shop's models.
    fn shop_frame_in(
        &mut self,
        main_light: &PreparedLight<'source>,
        overlay: &ShopOverlay<'source>,
        shop_assets: ShopAssets,
        work: &mut ShopWorkspace<'source>,
    ) -> Result<ShopFrame<'source>, SceneError> {
        let ShopAssets { tv: tv_asset, animate: animate_asset, dial: dial_asset, osaka: osaka_asset } = shop_assets;
        work.draws.clear();
        work.palette_rows.clear();
        uv_channels_into(&work.samples, &mut work.channels);
        let assets = self.assets;
        let catalog = self.catalog;
        let epoch = self.epoch;
        let view = overlay_view();
        let projection = overlay_projection(overlay.viewport);
        let camera = OverlayCamera {
            pv_rows: shader_rows(&math::multiply(&view, &projection)),
            projection_rows: shader_rows(&projection),
        };
        let root = overlay.tv_root;
        let root_translation = translation(root[0], root[1], 0.0);
        // The sprite needs its CLOTHR texture; names absent from the catalog are not drawn.
        let clothing = matches!(overlay.display, CandidateDisplay::Clothing(_));
        let sprite = match &overlay.display {
            CandidateDisplay::Clothing(name) => {
                assets.texture_name_indices.get(*name).map(|&index| assets.textures[index].name.as_str())
            }
            _ => None,
        };

        // The plate shows the card's image, or the texture its lines are composed into; an item with no card keeps the
        // model's own.
        let (plate, card) = match overlay.card {
            Some(ShopCardFace::Image(texture)) => (Some(texture.as_str()), None),
            Some(ShopCardFace::Lines(lines)) => {
                (Some(CARD_TEXTURE), Some(PreparedCard { lines, price: overlay.price }))
            }
            None => (None, None),
        };

        // TV frame, mascot and clothing parts in node order (ZWrite-on, except the sale-board-like planes).
        for &(scene_index, name, mesh) in &work.tv_nodes {
            if name == MONEY_BOX_NODE || ALWAYS_HIDDEN_NODES.contains(&name) {
                continue;
            }
            // CONFIRMED ending800-02 first/u8/u40: the ending receiver omits the
            // normal item plate; leaving its default HGM texture shows a kotatsu card.
            if name == ITEM_PLATE_NODE && overlay.ending_offer {
                continue;
            }
            let (texture, depth_write) = match name {
                ITEM_PLATE_NODE => (plate, false),
                CLOTH_SHADOW_NODE => (None, false),
                CLOTH_SPRITE_NODE => (sprite, true),
                _ => (None, true),
            };
            if name == CLOTH_SPRITE_NODE && sprite.is_none() {
                continue;
            }
            if matches!(name, CLOTH_SPRITE_NODE | CLOTH_SHADOW_NODE) && !clothing {
                continue;
            }
            let Some(world) = self.node_world(tv_asset, scene_index, &root_translation, epoch)? else { continue };
            push_mesh_draws(
                catalog,
                assets,
                tv_asset,
                mesh,
                name,
                world,
                &view,
                &projection,
                texture,
                &work.channels,
                depth_write,
                &mut work.draws,
            )?;
        }

        if overlay.updates >= 1
            && let Some((dial_index, _, dial_mesh)) = work.dial_node
        {
            let dial_node = self.pose.node_for_scene_node(dial_asset, dial_index)?;
            let dial_global = self.pose.global_at(dial_node, epoch)?;
            // One wheel on the second update, all eight from the third.
            let wheels = if overlay.updates >= 2 { DIAL_WHEELS } else { 1 };
            for (k, &position) in overlay.dial_positions.iter().enumerate().take(wheels) {
                let world = math::multiply(&dial_global, &wheel_transform(root, k, position));
                let start = work.draws.len();
                push_mesh_draws(
                    catalog,
                    assets,
                    dial_asset,
                    dial_mesh,
                    "money_dial",
                    world,
                    &view,
                    &projection,
                    None,
                    &[],
                    true,
                    &mut work.draws,
                )?;
                for draw in &mut work.draws[start..] {
                    draw.blend_queue_id = Some(BlendQueueId::ShopWheel(k));
                }
            }
        }
        // `00425b5b` submits money wheels before the `00426090` candidate, so equal-depth skin draws
        // follow the wheels and precede the money-box face, as in the BODYBLADE capture.
        if overlay.updates >= 1 {
            match overlay.display {
                CandidateDisplay::Accessory(group_name) => {
                    let model = &assets.assets[osaka_asset].model;
                    let group = model
                        .nodes
                        .iter()
                        .position(|node| node.name == group_name)
                        .ok_or_else(|| contract(format!("OSAKA has no {group_name} group")))?;
                    pose_locals_into(&self.pose, osaka_asset, model, Some(group), &mut work.locals)?;
                    let bounds = item_pieces_into(
                        &assets.assets[osaka_asset],
                        Some(group),
                        &work.locals,
                        &mut work.pieces,
                        &mut work.boxes,
                    );
                    if let Some((centre, w)) = bounds {
                        let item = item_world(ITEM_NUMERATOR / w, centre, overlay.spin, root);
                        for &(mesh, node_name, chain) in &work.pieces {
                            push_mesh_draws(
                                catalog,
                                assets,
                                osaka_asset,
                                mesh,
                                node_name,
                                math::multiply(&chain, &item),
                                &view,
                                &projection,
                                None,
                                &[],
                                true,
                                &mut work.draws,
                            )?;
                        }
                    }
                }
                CandidateDisplay::Item(name) => {
                    let asset = assets.require(name, "shop candidate")?;
                    let model = &assets.assets[asset].model;
                    // Every item of the content has a `*Handling` group; a mod's model without one is shown whole.
                    let handling = model.nodes.iter().position(|node| node.name.ends_with(HANDLING_SUFFIX));
                    // Receiver constructor 0043767b sets +2a=1. Its vt+10 branch at 00426333 submits
                    // the second bank-4 group `bodyBlade::the`, not a forced bone/mesh visibility gate.
                    let group =
                        if name == "BODYBLADE" {
                            let blade = model.nodes.iter().position(|node| node.name == "bodyBlade");
                            Some(blade.ok_or_else(|| {
                                contract("BODYBLADE has no receiver secondary group bodyBlade".into())
                            })?)
                        } else {
                            handling
                        };
                    pose_locals_into(&self.pose, asset, model, group, &mut work.locals)?;
                    let bounds =
                        item_pieces_into(&assets.assets[asset], group, &work.locals, &mut work.pieces, &mut work.boxes);
                    if let Some((centre, w)) = bounds {
                        let item = item_world(ITEM_NUMERATOR / w, centre, overlay.spin, root);
                        let item_view = math::multiply(&item, &view);
                        for &(mesh, node_name, chain) in &work.pieces {
                            let start = work.draws.len();
                            push_mesh_draws(
                                catalog,
                                assets,
                                asset,
                                mesh,
                                node_name,
                                math::multiply(&chain, &item),
                                &view,
                                &projection,
                                None,
                                &[],
                                true,
                                &mut work.draws,
                            )?;
                            for draw in &mut work.draws[start..] {
                                if draw.shader_family != ShaderFamily::Skin3 {
                                    continue;
                                }
                                let palette_start = work.palette_rows.len();
                                for binding in &assets.assets[asset].material_bones[draw.material_index] {
                                    let mut node = model.nodes.iter().position(|node|
                                        matches!(node.reference, NodeReference::Transform(transform) if transform == binding.transform))
                                        .ok_or_else(|| contract(format!("{name} skin bone {} has no scene node", binding.transform)))?;
                                    let mut bone_chain = work.locals[node].0;
                                    while Some(node) != handling {
                                        let Some(parent) = model.nodes[node].parent else {
                                            if handling.is_some() {
                                                return Err(contract(format!(
                                                    "{name} skin bone is outside its Handling group"
                                                )));
                                            }
                                            break;
                                        };
                                        node = parent;
                                        bone_chain = math::multiply(&bone_chain, &work.locals[node].0);
                                    }
                                    let bone = self.pose.node_for_transform(binding.asset, binding.transform)?;
                                    let matrix =
                                        math::multiply(self.pose.bind(bone)?, &math::multiply(&bone_chain, &item_view));
                                    let rows = shader_rows(&matrix);
                                    work.palette_rows.push([rows[0], rows[1], rows[2]]);
                                }
                                draw.palette_rows = palette_start..work.palette_rows.len();
                                // The secondary skinned draw has identity world; its item placement lives in the palette.
                                draw.world = math::IDENTITY;
                                draw.light_index = 2;
                                draw.ambient = self.gates.time_of_day_vectors[1];
                                draw.object_light_position = main_light.world_position;
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // Money box (its digits are drawn over the wheels), then the balloon.
        for &(scene_index, name, mesh) in work.tv_nodes.iter().filter(|(_, name, _)| *name == MONEY_BOX_NODE) {
            let Some(world) = self.node_world(tv_asset, scene_index, &root_translation, epoch)? else { continue };
            push_mesh_draws(
                catalog,
                assets,
                tv_asset,
                mesh,
                name,
                world,
                &view,
                &projection,
                None,
                &[],
                true,
                &mut work.draws,
            )?;
        }
        let (tip, balloon_camera) = if overlay.updates == 0 {
            (None, None)
        } else {
            let main = self.current_camera.ok_or_else(|| contract("shop balloon requires the main camera".into()))?;
            (Some(overlay.projected_balloon_tip(catalog, &math::multiply(&main.view, &main.projection))), Some(main))
        };
        push_balloon(catalog, assets, root_translation, &view, &projection, &mut work.draws, tip)?;

        // Sale board planes: ZWrite off, UV channels from the TVAnimateTexture clip.
        for &(scene_index, name, mesh) in &work.animate_nodes {
            let Some(world) = self.node_world(animate_asset, scene_index, &root_translation, epoch)? else { continue };
            push_mesh_draws(
                catalog,
                assets,
                animate_asset,
                mesh,
                name,
                world,
                &view,
                &projection,
                None,
                &work.channels,
                false,
                &mut work.draws,
            )?;
        }

        // The source's stable sort by depth. Every draw carries its place in source order (`queue_sequence`, set when it
        // is pushed), so an unstable sort on the depth and then on that place is the stable sort, without its buffer.
        work.draws.sort_unstable_by(|a, b| {
            let group = |draw: &PreparedDraw<'_, '_>| u8::from(!draw.depth_write);
            group(a)
                .cmp(&group(b))
                .then_with(|| {
                    let (za, zb) = (a.world[14], b.world[14]);
                    if a.depth_write { zb.total_cmp(&za) } else { za.total_cmp(&zb) }
                })
                .then_with(|| a.queue_sequence.cmp(&b.queue_sequence))
        });
        let skin_light = if work.palette_rows.is_empty() {
            None
        } else {
            let position = [main_light.world_position[0], main_light.world_position[1], main_light.world_position[2]];
            Some(PreparedLight {
                sequence: main_light.sequence,
                source_transform_name: main_light.source_transform_name,
                rgba: main_light.rgba,
                world_position: main_light.world_position,
                view_position: math::transform_point4(position, &view),
            })
        };
        let ui = UiKind::Shop {
            tv_root: root,
            tv_live: overlay.updates > 0,
            balloon_live: overlay.updates > 1,
            balloon_camera,
        };
        let light = overlay_light(catalog);
        Ok(ShopFrame { camera, light, skin_light, viewport: overlay.viewport, ui, card })
    }
}

fn refresh_balloon_ui(
    presentation: &mut super::PreparedScene<'_, '_>,
    updates: u32,
    camera: crate::scene::CameraMatrices,
) {
    // The retained frame re-anchors this tip on a new canvas from the camera and root stage it was taken with.
    if let Some(UiKind::Shop { balloon_live, balloon_camera, .. }) = presentation.ui.as_mut().map(|ui| &mut ui.kind) {
        *balloon_live = updates > 1;
        *balloon_camera = Some(camera);
    }
}
