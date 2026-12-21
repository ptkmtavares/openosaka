use openosaka_scene::scene::{PreparedScene, SceneAssets};

use crate::{RenderError, shadow::casters::TriangleCache};

/// The casters of the lighting comparison, in world space, as unindexed triangle lists.
pub(crate) struct ComparisonTriangles {
    /// Every rigid opaque triangle, the floor and Osaka's rigid parts too, which the comparison has always counted.
    pub(crate) rigid: Vec<[f32; 4]>,
    /// The skinned and cloth triangles.
    pub(crate) moving: Vec<[f32; 4]>,
}

impl ComparisonTriangles {
    /// Extracts the casters of `scene` as one frame, with nothing yet known to have moved.
    pub(crate) fn extract(assets: &SceneAssets, scene: &PreparedScene<'_, '_>) -> Result<Self, RenderError> {
        let mut cache = TriangleCache::new(assets);
        cache.update(assets, scene)?;
        let triangles = cache.triangles;
        let mut rigid = triangles.rigid;
        rigid.extend(triangles.decals);
        rigid.extend(triangles.moved);
        Ok(Self { rigid, moving: triangles.moving })
    }
}
