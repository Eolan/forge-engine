//! GPU-driven meshlet rendering (`shaders/meshlet.slang`, `shaders/hzb.slang`).
//!
//! [`MeshletSceneBuilder`] concatenates any number of meshlet meshes and instances into the
//! GPU tables; [`MeshletRenderer`] owns the hierarchical-Z pyramid, the pipelines and the
//! per-slot frame blocks, and declares the passes of the two-pass occluded draw into the
//! render graph (the depth buffer is a transient of the frame). Culling runs in compute and
//! compacts the visible clusters into one list, which the mesh shader draws or, on GPUs
//! without `VK_EXT_mesh_shader`, one `vkCmdDrawIndexedIndirectCount` ([`GeometryPath`]).
//! Clusters smaller than a few pixels go to a software rasteriser in compute instead, which
//! keeps 64-bit samples (depth and visibility id, with an atomic maximum) where it beats the
//! hardware's pixel; a merge pass writes them into the visibility buffer and the depth.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use bytemuck::{Pod, Zeroable};
use forge_geom::{GpuMeshlet, MeshletMesh, PAGE_NONE, PAGE_SIZE, SkinnedMesh};

use crate::cells::CellPos;
use crate::material::motion::{MaterialMotion, Slideshow};
use crate::material::{GpuMaterial, TextureSet, gpu_rows};
use crate::opacity;
use crate::probes::ProbeLight;
use crate::raytrace::{self, SceneRays};
use crate::skin::{HeightField, SceneSkins, SkinPush, SkinSource};
use crate::sky::SkyLight;
use crate::streaming::{
    self, PageSource, PageStore, PageStreamer, Residency, StartView, StreamingStats,
};
use crate::water::WetGround;
use forge_core::material::{MaterialId, MaterialTable, ShadingClass};
use forge_gpu::{
    Buffer, BufferAccess, BufferDesc, ComputePipelineDesc, Device, FRAMES_IN_FLIGHT, FrameGraph,
    FrameSlot, FullscreenPipelineDesc, GpuError, GraphBuffer, GraphImage, ImageAccess, ImageDesc,
    ImageHandle, MemoryCategory, MemoryLocation, MeshPipelineDesc, Pipeline, QueueKind, Result,
    ShaderCompiler, ShaderStage, TransientBufferDesc, TransientDesc, VertexPipelineDesc, vk,
};
use glam::{DQuat, DVec3, IVec3, Mat4, Quat, Vec2, Vec3, Vec4};

pub(crate) mod dynamic;
mod feedback;
mod pick;
pub(crate) use feedback::{NEED_BIAS, NO_WANT};
pub use pick::{MAX_PICKS, Picked, PickedInstance, PickedWhat};
mod static_edits;
pub use dynamic::{DynamicCapacity, EditMark, InstanceFadeEdge, MeshRays, SceneEdit, SceneEditor};

/// Culling flags, mirrored in `meshlet.slang`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CullFlags(pub u32);

impl CullFlags {
    /// Keep the culling camera fixed while the view moves.
    pub const FREEZE: u32 = 1;
    /// Normal-cone backface culling.
    pub const CONE: u32 = 2;
    /// Frustum culling of instances and meshlets.
    pub const FRUSTUM: u32 = 4;
    /// Two-pass hierarchical-Z occlusion culling.
    pub const OCCLUSION: u32 = 8;
    /// Colour every meshlet differently (debug view).
    pub const MESHLET_COLORS: u32 = 16;
    /// Draw the meshlets that cone or occlusion culling rejected, tinted red, instead of
    /// skipping them: a correctly culled meshlet is back-facing or hidden and leaves no
    /// pixel, so every red pixel is a culling error (debug view).
    pub const SHOW_CULLED: u32 = 32;
    /// Select clusters by projected LOD error; off draws level 0 only (full detail).
    pub const LOD: u32 = 64;
    /// Colour every cluster by its LOD level (debug view).
    pub const LOD_COLORS: u32 = 128;
    /// Disable the per-group LOD window (debug: every group tests its clusters).
    pub const GROUP_WINDOW_OFF: u32 = 256;
    /// Tint the pixels the software rasteriser drew (debug view).
    pub const SHOW_RASTER: u32 = 1024;
    /// Trace the sun's shadows (issue #45; a scene with a top-level acceleration structure).
    pub const SHADOWS: u32 = 8192;
    /// Show the ambient occlusion in grey instead of the shading (issue #48; debug view).
    pub const SHOW_AO: u32 = 16384;
    /// Under a sky, reflect it: Fresnel-weighted, sharp on smooth surfaces (issue #49).
    pub const SKY_REFLECTIONS: u32 = 32768;
    /// On the smooth rows, trace the mirror ray against the TLAS instead of reading the sky
    /// alone (issue #50; with `SKY_REFLECTIONS`, a TLAS and ray queries).
    pub const RAY_REFLECTIONS: u32 = 65536;
    /// Translucent ice: the sun through its thickness, by rays (issue #59; with a TLAS and ray
    /// queries).
    pub const TRANSLUCENCY: u32 = 131072;
    /// Under a sky, show the diffuse light alone on white surfaces instead of the shading:
    /// the probes' where they reach, else the open sky's (issue #53; debug view).
    pub const SHOW_GI: u32 = 262144;
    /// The sun's shadow from 256 rays a pixel and frame, without the denoiser: the reference
    /// it is judged by (#172; a development view, `--shadow-reference`).
    pub const SHADOW_REFERENCE: u32 = 1 << 23;
    /// With probe regions (D-068), tint each surface by the region whose probes light it: a
    /// colour per room, green in a window's reveal, a doorway from its sides' colours, white in
    /// a house's body, black outside, and red where none of the region's probes stood near and
    /// every probe lit it (debug view).
    pub const SHOW_REGIONS: u32 = 1 << 25;
    /// Tint blue the clusters of the meshes instances cross to on their ladders (D-075,
    /// [`MeshletSceneBuilder::set_ladder`]): a crossing instance shows both, dithered (debug
    /// view).
    pub const SHOW_LADDER: u32 = 1 << 26;
    /// The surfaces' base colour, unlit, instead of the shading: an impostor's bake (D-075
    /// step 4, [`crate::impostor`]). With an exposure of π over the sun's illuminance the
    /// target holds the albedo itself.
    pub const BAKE_ALBEDO: u32 = 1 << 27;
    /// Their shading normal (scene frame, × 0.5 + 0.5) instead of the shading, as
    /// [`Self::BAKE_ALBEDO`] does the base colour.
    pub const BAKE_NORMAL: u32 = 1 << 28;
    /// GGX without its multiple-scattering compensation (D-086): Falcor's, for the material
    /// chart's comparisons (`FLAG_SINGLE_SCATTER` in the shader).
    pub const SINGLE_SCATTER: u32 = 1 << 29;
    /// The whole scene is indoors (a room authored as one: the lab's Cornell box, classroom,
    /// bedroom, kitchen), so SHaRC lights every bounce's hit under `r.gi.cache auto` (D-090,
    /// `FLAG_INDOORS` in the shader).
    pub const INDOORS: u32 = 1 << 30;
    /// `r.gi.cache auto` (D-090): SHaRC lights a bounce's hit indoors alone, the probes elsewhere
    /// (`FLAG_SHARC_AUTO`, `sharc_here` in the shader).
    pub const SHARC_AUTO: u32 = 1 << 31;
    /// Everything on except the debug views.
    pub const DEFAULT: Self = Self(Self::CONE | Self::FRUSTUM | Self::OCCLUSION | Self::LOD);

    /// Whether a bit is set.
    pub fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }
    /// Toggles a bit.
    pub fn toggle(&mut self, bit: u32) {
        self.0 ^= bit;
    }
}

/// `MESH_WINDOWED_GROUND` in the shader: a mesh's fragments inside the frame's ground window are
/// not drawn ([`MeshletSceneBuilder::set_windowed_ground`], #197).
const MESH_WINDOWED_GROUND: u32 = 1;
/// `MESH_SCENE_SHADED` in the shader: a ground window's mesh, its rows shaded where it stands
/// in the scene ([`MeshletSceneBuilder::set_ground_window_mesh`], #197).
const MESH_SCENE_SHADED: u32 = 2;

/// `INSTANCE_STILL` in the shader: a mover with no motion of its own this frame
/// ([`MeshletScene::set_movers_still`], #197).
const INSTANCE_STILL: u32 = 1;
/// `Instance::flags`: a dynamic scene's slot no instance holds (#220, `INSTANCE_VACANT` in the
/// shader).
const INSTANCE_VACANT: u32 = 2;
/// `Instance::flags`: a dynamic scene's instance that dissolves in and out by distance (D-106,
/// [`SceneEditor::set_instance_fade`], `INSTANCE_FADES` in the shader).
const INSTANCE_FADES: u32 = 128;
/// `Instance::flags`: a coarse stand-in ([`Visibility::coarse`], `INSTANCE_COARSE` in the shader).
const INSTANCE_COARSE: u32 = 512;
/// `Instance::flags`: a hull the shadow rays pass out of ([`Visibility::hull`], `INSTANCE_HULL` in
/// the shader).
const INSTANCE_HULL: u32 = 1024;
/// `Instance::flags`: an instance in a D-106 handover whose ray hits are tested stochastically
/// against its drawn share ([`Visibility::fading`], `INSTANCE_FADING` in the shader, D-110).
const INSTANCE_FADING: u32 = 8192;
/// `Instance::flags`: an instance with a side it goes across (D-106, a stand-in): its shadow rays
/// start clear of the pieces replacing it (`INSTANCE_GOES` in the shader).
const INSTANCE_GOES: u32 = 256;

/// What sees an instance (#301): the picture and each world of rays. A stand-in the probes' rays
/// meet in place of leaf cards is [`Visibility::PROBES`], the cards it stands for
/// `Visibility { probes: false, ..Visibility::ALL }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Visibility {
    /// Drawn in the picture (culled and rasterised).
    pub drawn: bool,
    /// Met by the shadow rays: the sun's and the lamps', the particles' and the dust's (from
    /// points nearer than the scene's far shadows, [`MeshletSceneBuilder::set_far_shadows`]).
    pub shadows: bool,
    /// Met by the shadow rays from points at the scene's far shadows' distance and beyond
    /// (D-075 step 3): a tree's cards are not, its opaque proxy alone is.
    pub far_shadows: bool,
    /// Met by the probes' rays, and their hits' shadow rays.
    pub probes: bool,
    /// Met by the mirror rays (the resolve's, the water's and the glass's), and their hits'
    /// shadow rays.
    pub mirrors: bool,
    /// A coarse stand-in (D-106), a hollow shell: its surfaces keep the probes' light and take no
    /// traced bounce, and a traced ray meeting its back takes the probes' light too. As anything
    /// else, those rays' hits on backs came back black.
    pub coarse: bool,
    /// A hull round other instances (D-106: a stand-in for a building, some of whose finer
    /// pieces are in the scene with it): a shadow ray meets it from its front alone, so a ray
    /// that starts inside it passes out. For a shell that encloses a volume with its triangles
    /// wound to face out; a sheet marked so would cast from one side only.
    pub hull: bool,
    /// In a D-106 fade crossing (D-110): flagged non-opaque in the TLAS so rays meet it with the
    /// same probability as its drawn share when `r.rays.fade` (`MeshletRenderer::fade_rays`) is on.
    pub fading: bool,
    /// Drawn in a reflection cube's faces where the cube is its room's light (D-108 without
    /// probes, #416): a house's furniture is not. A cube sees its room from one point, and a table
    /// beside that point fills a share of its view it has none of in the room's surface. Its own
    /// bit, not the probes': a tree's leaf cards are out of the probes' rays too (a proxy stands
    /// in for them there), and a cube without them saw the open sky where the tree stands (#417).
    pub rooms: bool,
    /// Drawn in the heights seen from above, which the light without rays is marched against
    /// (D-108 step 6): a plant is not (#418). The heights hold a column solid from its top to
    /// the ground, a building's; a tree's crown stood in them as a roof over its own leaves and
    /// over the lawn beneath it, which took a third of a path's light. Its shadow is the rings'.
    pub heights: bool,
}

impl Visibility {
    /// Everything sees it: an instance's default.
    pub const ALL: Visibility = Visibility {
        drawn: true,
        shadows: true,
        far_shadows: true,
        probes: true,
        mirrors: true,
        coarse: false,
        hull: false,
        fading: false,
        rooms: true,
        heights: true,
    };

    /// Nothing sees it: hidden (#323, [`MeshletScene::set_static_visibility`]).
    pub const NONE: Visibility = Visibility {
        drawn: false,
        shadows: false,
        far_shadows: false,
        probes: false,
        mirrors: false,
        coarse: false,
        hull: false,
        fading: false,
        rooms: true,
        heights: true,
    };

    /// Only the probes' rays meet it: a stand-in for their light (#297's crown proxies).
    pub const PROBES: Visibility = Visibility {
        drawn: false,
        shadows: false,
        far_shadows: false,
        probes: true,
        mirrors: false,
        coarse: false,
        hull: false,
        fading: false,
        rooms: true,
        heights: true,
    };

    /// Only the shadow rays from far points meet it (D-075 step 3): a tree's opaque proxy, its
    /// cards `Visibility { far_shadows: false, ..Visibility::ALL }`.
    pub const FAR_SHADOWS: Visibility = Visibility {
        drawn: false,
        shadows: false,
        far_shadows: true,
        probes: false,
        mirrors: false,
        coarse: false,
        hull: false,
        fading: false,
        rooms: true,
        heights: true,
    };

    /// Its `Instance::flags` bits (`INSTANCE_NO_*` in the shader).
    fn flags(self) -> u32 {
        (if self.drawn { 0 } else { INSTANCE_NO_RASTER })
            | (if self.shadows {
                0
            } else {
                INSTANCE_NO_SHADOW_RAYS
            })
            | (if self.far_shadows {
                0
            } else {
                INSTANCE_NO_FAR_SHADOW_RAYS
            })
            | (if self.probes {
                0
            } else {
                INSTANCE_NO_PROBE_RAYS
            })
            | (if self.mirrors {
                0
            } else {
                INSTANCE_NO_MIRROR_RAYS
            })
            | (if self.coarse { INSTANCE_COARSE } else { 0 })
            | (if self.hull { INSTANCE_HULL } else { 0 })
            | (if self.fading { INSTANCE_FADING } else { 0 })
            | (if self.rooms {
                0
            } else {
                INSTANCE_NO_ROOM_LIGHT
            })
            | (if self.heights { 0 } else { INSTANCE_NO_HEIGHTS })
    }
}

impl Default for Visibility {
    fn default() -> Self {
        Self::ALL
    }
}

/// `Instance::flags`: left out of the picture (#301, `INSTANCE_NO_RASTER` in the shader).
const INSTANCE_NO_RASTER: u32 = 4;
/// `Instance::flags`: not met by the shadow rays (#301).
const INSTANCE_NO_SHADOW_RAYS: u32 = 8;
/// `Instance::flags`: not met by the probes' rays (#301).
const INSTANCE_NO_PROBE_RAYS: u32 = 16;
/// `Instance::flags`: not met by the mirror rays (#301).
const INSTANCE_NO_MIRROR_RAYS: u32 = 32;
/// `Instance::flags`: not met by the shadow rays from far points (D-075 step 3).
const INSTANCE_NO_FAR_SHADOW_RAYS: u32 = 64;
/// `Instance::flags`: left out of a cube's faces where the cube is its room's light (#416).
const INSTANCE_NO_ROOM_LIGHT: u32 = 2048;
/// `Instance::flags`: left out of the heights seen from above (#418).
const INSTANCE_NO_HEIGHTS: u32 = 4096;
/// `Instance::flags`: a crown's volume (D-114, `INSTANCE_CROWN` in the shader): in the crowns'
/// structure of rays alone, its top-level record carrying its first sphere in the crowns' table.
const INSTANCE_CROWN: u32 = 16384;
/// `Instance::flags`: a mesh in the crowns' structure alone (D-114, `INSTANCE_CROWN_WORLD` in
/// the shader): a plant's wood, met beside its crown's volume.
const INSTANCE_CROWN_WORLD: u32 = 32768;
/// `Instance::flags`: a far-shadow stand-in whose crown is in the scene as a volume too (D-114,
/// `INSTANCE_CROWN_STANDIN` in the shader): the rays that meet the crowns' volumes leave it out;
/// the far shadow rings and every other far ray keep it.
const INSTANCE_CROWN_STANDIN: u32 = 65536;
/// The worlds of rays (`RAY_*` in the shader: the shadow rays, the probes', the mirrors', the far
/// shadow rays) an instance of `flags` is met by: the bits its top-level record's mask keeps
/// (`tlas_instances_main`).
fn ray_worlds(flags: u32) -> u32 {
    // In the crowns' structure alone (D-114): in none of the scene's worlds.
    if flags & (INSTANCE_CROWN | INSTANCE_CROWN_WORLD) != 0 {
        return 0;
    }
    [
        (INSTANCE_NO_SHADOW_RAYS, 1),
        (INSTANCE_NO_PROBE_RAYS, 2),
        (INSTANCE_NO_MIRROR_RAYS, 4),
        (INSTANCE_NO_FAR_SHADOW_RAYS, 8),
    ]
    .into_iter()
    .filter(|&(off, _)| flags & off == 0)
    .fold(0, |worlds, (_, ray)| worlds | ray)
}

/// Every `Instance::flags` bit [`Visibility`] sets.
const INSTANCE_VISIBILITY: u32 = INSTANCE_NO_RASTER
    | INSTANCE_COARSE
    | INSTANCE_HULL
    | INSTANCE_FADING
    | INSTANCE_NO_SHADOW_RAYS
    | INSTANCE_NO_FAR_SHADOW_RAYS
    | INSTANCE_NO_PROBE_RAYS
    | INSTANCE_NO_MIRROR_RAYS
    | INSTANCE_NO_ROOM_LIGHT
    | INSTANCE_NO_HEIGHTS;

/// The visibility bits of a static instance a pool's mover shows (#338), from its own: the
/// probes' rays alone see it, where it stood, as before; nothing else does (the mover is drawn
/// and met by the other rays). The probes do not trace the movers by default
/// ([`crate::ProbeParams::movers`]), and a tree promoted without them brightened the ground
/// round it by up to 109 levels in a second; they settle slower than a door swings.
fn promoted_visibility(visibility: u32) -> u32 {
    (Visibility::NONE.flags() & !INSTANCE_NO_PROBE_RAYS) | (visibility & INSTANCE_NO_PROBE_RAYS)
}

/// No ground window: its least corner past its greatest.
const NO_GROUND_WINDOW: [f32; 4] = [1.0, 1.0, 0.0, 0.0];

/// A planet the scene stands on (#220, [`MeshletScene::set_planet`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanetView {
    /// The culling camera from the planet's centre, world axes, metres.
    pub camera: DVec3,
    /// The radius of its sea's level (or its map's reference), metres.
    pub radius: f64,
    /// Its north, world axes.
    pub axis: Vec3,
    /// Its latitude 0, longitude 0, world axes.
    pub meridian: Vec3,
    /// Whether the ground under its reference is sea (the Earth's) or ground (the Moon's).
    pub sea: bool,
    /// Its colour map's sampled index ([`crate::material::TextureSet::sampled`]): an
    /// equirectangular image of the whole body, the north row first, longitude from −180°,
    /// which tints its layers, or with `colour_albedo` stands for them seen from afar; `None` for
    /// none.
    pub colour_map: Option<u32>,
    /// The colour map is the ground's albedo where a pixel spans hundreds of metres (the Earth's),
    /// not a tint of its layers (the Moon's).
    pub colour_albedo: bool,
    /// Its sea mask's sampled index (white over the sea, the colour map's projection): from afar
    /// the sea follows it rather than the tiles' triangles; `None` for none.
    pub sea_mask: Option<u32>,
}

/// [`PlanetView`] as the frame block holds it (`Frame::planet` and after it in `meshlet.slang`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct GpuPlanet {
    camera: [f32; 4],
    axis: [f32; 4],
    meridian: [f32; 4],
    map: [u32; 4],
}

impl Default for GpuPlanet {
    /// No planet: a radius of 0, no colour map.
    fn default() -> Self {
        Self {
            camera: [0.0; 4],
            axis: [0.0; 4],
            meridian: [0.0; 4],
            map: [u32::MAX, 0, 0, u32::MAX],
        }
    }
}

/// `FLAG_SW_RASTER` in the shader: set by the renderer, from [`DrawParams::sw_raster`], in both
/// passes' frame blocks.
const FLAG_SW_RASTER: u32 = 512;
/// `FLAG_CUTOUTS` in the shader: set by the renderer when the scene has cut-out or double-sided
/// rows ([`MeshletScene::cutouts`], #171).
const FLAG_CUTOUTS: u32 = 1 << 22;
/// `FLAG_JELLY` in the shader: set by the renderer when the scene has jelly rows
/// ([`MeshletScene::jelly`], #180).
const FLAG_JELLY: u32 = 1 << 24;
/// `FLAG_PREV_PYRAMID` in the shader: set by the renderer when pass 1 has a previous pyramid.
const FLAG_PREV_PYRAMID: u32 = 2048;
/// `FLAG_STREAMING` in the shader: set by the renderer for a streamed scene (the LOD cut
/// follows the resident pages and records the pages it wants, see `crate::streaming`).
const FLAG_STREAMING: u32 = 4096;
/// `FLAG_INSTANCE_OCCLUSION` in the shader: set by the renderer, from
/// [`DrawParams::instance_occlusion`], when instance cull 1 defers the instances the previous
/// pyramid hides to instance cull 2 (issue #38).
const FLAG_INSTANCE_OCCLUSION: u32 = 524_288;
/// `FLAG_HIDDEN_INSTANCES` in the shader: instance cull 1 counts the instances the previous
/// pyramid hides (what [`InstanceOcclusion::Auto`] decides from), set with
/// `FLAG_INSTANCE_OCCLUSION` and while auto mode watches a scene large enough to turn it on.
const FLAG_HIDDEN_INSTANCES: u32 = 1_048_576;
/// `FLAG_INSTANCE_CELLS` in the shader: a cell cull tests the instances 64 at a time before
/// instance cull 1 (issue #38; [`DrawParams::instance_cells`]).
const FLAG_INSTANCE_CELLS: u32 = 2_097_152;

/// Scenes with at least this many instances cull them by cells first (with
/// [`DrawParams::instance_cells`]); below, the cell cull's pass costs more than it skips.
pub const INSTANCE_CELLS_MIN: u32 = 65_536;

/// When the software rasteriser draws the dense clusters ([`DrawParams::sw_raster`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwRaster {
    /// Never: every cluster is drawn in hardware.
    Off,
    /// When the frames hold enough dense triangles to repay its fixed cost (a raster pass and
    /// a full-screen merge): from [`SW_RASTER_AUTO_ON`] dense triangles a frame until they
    /// fall below [`SW_RASTER_AUTO_OFF`]. Both ways give the same pixels.
    #[default]
    Auto,
    /// Every frame (the A/B harness, measurements).
    On,
}

impl SwRaster {
    /// Every mode, in the order R cycles them.
    pub const ALL: [Self; 3] = [Self::Off, Self::Auto, Self::On];

    /// Name for displays and the command line.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::On => "on",
        }
    }

    /// The mode after this one.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Auto,
            Self::Auto => Self::On,
            Self::On => Self::Off,
        }
    }
}

impl std::str::FromStr for SwRaster {
    type Err = String;

    fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|m| m.name().eq_ignore_ascii_case(text))
            .ok_or_else(|| format!("unknown software raster mode {text:?}: off, auto or on"))
    }
}

/// When instance cull 1 defers the instances the previous frame's pyramid hides to instance
/// cull 2, which tests them against this frame's (issue #38; [`DrawParams::instance_occlusion`]).
/// Only with occlusion on. Every mode gives the same pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InstanceOcclusion {
    /// Never: the cluster culls test every cluster of every instance in the frustum.
    Off,
    /// While most instances in the frustum are hidden, and enough of them to repay the second
    /// instance cull: from [`INSTANCE_OCCLUSION_AUTO_ON`] of them until below
    /// [`INSTANCE_OCCLUSION_AUTO_OFF`].
    #[default]
    Auto,
    /// Every frame (the A/B harness, measurements).
    On,
}

impl InstanceOcclusion {
    /// Every mode.
    pub const ALL: [Self; 3] = [Self::Off, Self::Auto, Self::On];

    /// Name for displays and the command line.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::On => "on",
        }
    }
}

impl std::str::FromStr for InstanceOcclusion {
    type Err = String;

    fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|m| m.name().eq_ignore_ascii_case(text))
            .ok_or_else(|| format!("unknown instance occlusion mode {text:?}: off, auto or on"))
    }
}

/// [`InstanceOcclusion::Auto`] turns on once this share of the instances in the frustum, and
/// at least [`INSTANCE_OCCLUSION_AUTO_MIN`] of them, were hidden by the previous pyramid.
pub const INSTANCE_OCCLUSION_AUTO_ON: f32 = 0.6;
/// [`InstanceOcclusion::Auto`] turns off below this share, or below half the minimum.
pub const INSTANCE_OCCLUSION_AUTO_OFF: f32 = 0.5;
/// The fewest hidden instances for which [`InstanceOcclusion::Auto`] turns on.
pub const INSTANCE_OCCLUSION_AUTO_MIN: u32 = 65_536;

/// [`InstanceOcclusion::Auto`]'s decision after a frame with `in_frustum` instances in the
/// frustum, `hidden` of them hidden by the previous pyramid, from its state `on`. Between the
/// two thresholds it stays as it was, so a share near one does not flip it every frame.
fn instance_occlusion_worth_it(on: bool, hidden: u32, in_frustum: u32) -> bool {
    let share = hidden as f32 / in_frustum.max(1) as f32;
    if on {
        share >= INSTANCE_OCCLUSION_AUTO_OFF && hidden >= INSTANCE_OCCLUSION_AUTO_MIN / 2
    } else {
        share >= INSTANCE_OCCLUSION_AUTO_ON && hidden >= INSTANCE_OCCLUSION_AUTO_MIN
    }
}

/// [`SwRaster::Auto`] turns the software rasteriser on from this many dense triangles a frame.
pub const SW_RASTER_AUTO_ON: u32 = 1_500_000;
/// ...and off again below this many.
pub const SW_RASTER_AUTO_OFF: u32 = 750_000;

const PASS_PREVIOUSLY_VISIBLE: u32 = 1;
const PASS_REMAINDER: u32 = 2;
const PASS_SINGLE: u32 = 3;
const TASK_GROUP_SIZE: u32 = 32;
const STAT_COUNT: usize = 18;
const STATS_BYTES: u64 = (STAT_COUNT * 4) as u64;
/// LOD levels a mesh may have on the GPU (mirrors `forge_geom::MAX_LEVELS`).
const LOD_LEVELS: usize = forge_geom::MAX_LEVELS as usize;
const FRAME_BLOCK_STRIDE: u64 = 1152;

/// Mirrors `Mesh` in `meshlet.slang` (400 bytes).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuMesh {
    meshlet_offset: u32,
    meshlet_count: u32,
    triangle_count: u32,
    level_count: u32,
    center: [f32; 3],
    radius: f32,
    /// Cluster offsets per LOD level relative to `meshlet_offset`, plus the end.
    level_offset: [u32; LOD_LEVELS + 1],
    /// A skinned mesh's first cluster in the skin pass's table (#165), `u32::MAX` for others:
    /// the motion vectors find its vertices' previous positions through it.
    skin: u32,
    /// 1 when its payloads carry a UV stream (D-047, `forge_geom::page::Layout::uvs`).
    uvs: u32,
    /// `MESH_WINDOWED_GROUND` and `MESH_SCENE_SHADED` (#197).
    flags: u32,
    /// Per level: the smallest `self_error` of its clusters.
    self_error_min: [f32; LOD_LEVELS],
    /// Per level: the largest `parent_error` (infinite when the level holds a root).
    parent_error_max: [f32; LOD_LEVELS],
    /// Per level: how far a cluster's `self` sphere reaches from the mesh centre.
    self_reach_max: [f32; LOD_LEVELS],
    /// Per level: the same for the `parent` spheres.
    parent_reach_max: [f32; LOD_LEVELS],
    /// The DAG's roots, local indices, when there are at most [`MAX_SHORTCUT_ROOTS`].
    roots: [u32; MAX_SHORTCUT_ROOTS],
    /// How many of `roots` there are; 0 when the mesh has more (no root shortcut).
    root_count: u32,
    /// The largest `self_error` of the roots.
    root_error_max: f32,
    /// How far the roots' `self` spheres reach from the mesh centre.
    root_reach_max: f32,
    /// The material its instances take unless they name their own (GPU placement reads it).
    material: u32,
    /// The next mesh on its ladder (D-075, [`MeshletSceneBuilder::set_ladder`]), `u32::MAX` for
    /// none, [`LADDER_VANISH`] for nothing ([`MeshletSceneBuilder::set_fade`]); the size of an
    /// instance's sphere on screen, output pixels across, at which it is half crossed; and the
    /// band's half width, a share of that size.
    ladder_next: u32,
    ladder_px: f32,
    ladder_band: f32,
    ladder_pad: u32,
}

/// `Mesh::ladder_next` for a mesh that dissolves away with nothing after it (`LADDER_VANISH` in
/// the shader, [`MeshletSceneBuilder::set_fade`], #343).
const LADDER_VANISH: u32 = u32::MAX - 1;

/// The most crossings a ladder is followed down (`LADDER_STEPS` in the shader, #332).
const LADDER_STEPS: usize = 3;

/// The size on screen, output pixels across, at which a mesh's own crossing (its next step on a
/// ladder, or its fade) is half done, `size_px` asked, when a ladder crosses into the mesh at
/// `into_px` ([`MeshletSceneBuilder::set_ladder`]): never above it, so a plant whose shells come
/// in small keeps them, or its cards, down to that size before its impostor takes over (#363:
/// the village's shrubs, their impostors softer than their cards at 40 px). The crossings may
/// still overlap; the culls run the fade beside the crossing into it. The plants' impostors
/// take the same size ([`crate::impostor`]).
pub fn step_after(size_px: f32, into_px: f32) -> f32 {
    size_px.max(1.0).min(into_px.max(1.0))
}

impl GpuMesh {
    /// What an instance can put in either work list: all its groups of 32 clusters, or its
    /// roots.
    fn work_bound(&self) -> u32 {
        self.meshlet_count
            .div_ceil(TASK_GROUP_SIZE)
            .max(self.root_count)
    }
}

/// Roots a mesh may have for the instance cull's root shortcut (`instance_roots` in
/// `meshlet.slang`): an instance whose roots are all fine enough lists them in the root list
/// instead of taking work items.
const MAX_SHORTCUT_ROOTS: usize = 4;
const _: () = assert!(std::mem::size_of::<GpuMesh>() == 416);

/// Mirrors `Instance` in `meshlet.slang` (96 bytes): an integer cell and an `f32` offset for
/// the position, a quaternion and a scale for the transform (issue #93): the largest axis's scale
/// and each axis's share of it (`stretch`, 1 for a uniform scale).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuInstance {
    /// The cell its position lies in ([`CellPos`], issue #93).
    cell: [i32; 3],
    mesh: u32,
    /// Metres from the cell's corner.
    local: [f32; 3],
    /// The largest of the three axes' scales.
    scale: f32,
    /// Unit quaternion, xyz w.
    rotation: [f32; 4],
    /// The bounding sphere's centre, from the same cell's corner.
    center: [f32; 3],
    radius: f32,
    id: u32,
    /// Its row in the material table.
    material: u32,
    /// `INSTANCE_STILL` (#197).
    flags: u32,
    /// Its own texture's sampled index plus one, 0 for none: a planet's tile's normal map
    /// ([`MeshletSceneBuilder::set_instance_texture`], #220).
    texture: u32,
    /// Each axis's scale over `scale`, at most 1: `[1, 1, 1]` for a uniform scale (an authored
    /// scene's instances are often stretched along one axis, [`MeshletSceneBuilder::add_instance_scaled`]).
    stretch: [f32; 3],
    /// The lamps' channels its surfaces take ([`MeshletSceneBuilder::set_instance_channels`],
    /// D-102); 0: every lamp.
    channels: u32,
}

const _: () = assert!(std::mem::size_of::<GpuInstance>() == 96);

/// A scale's largest axis and each axis's share of it ([`GpuInstance::stretch`]); a uniform
/// scale is kept as it is, its shares exactly 1, and one whose axes differ by under a hundred
/// thousandth (a turned uniform matrix's decomposition, an ulp apart) is taken as uniform. A
/// stretched one's axes are taken as their magnitudes (no mirroring), each share at least 1e-4
/// (a flattened axis's normals stay finite).
pub(crate) fn split_scale(scale: Vec3) -> (f32, [f32; 3]) {
    if scale.x == scale.y && scale.y == scale.z {
        return (scale.x, [1.0; 3]);
    }
    let magnitude = scale.abs();
    let largest = magnitude.max_element();
    if largest <= 0.0 {
        return (0.0, [1.0; 3]);
    }
    if largest - magnitude.min_element() <= 1e-5 * largest {
        return (largest, [1.0; 3]);
    }
    (
        largest,
        (magnitude / largest).max(Vec3::splat(1e-4)).to_array(),
    )
}

/// Mirrors `Frame` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuFrame {
    view_proj: [f32; 16],
    cull_view_proj: [f32; 16],
    cull_view: [f32; 16],
    /// The previous frame's culling view (with `FLAG_PREV_PYRAMID`).
    prev_cull_view: [f32; 16],
    planes: [[f32; 4]; 6],
    /// The culling camera's cell (xyz; issue #93).
    camera_cell: [i32; 4],
    /// The camera in the scene frame (xyz): where the rays and the probes live.
    camera_in_scene: [f32; 4],
    /// The culling camera's offset in its cell, metres.
    camera_local: [f32; 3],
    instance_count: u32,
    /// Slots in `work`.
    work_capacity: u32,
    flags: u32,
    pass: u32,
    hzb_image: u32,
    hzb_size: [u32; 2],
    p00: f32,
    p11: f32,
    znear: f32,
    sun_dir: [f32; 3],
    draw_jitter: [f32; 2],
    lod_threshold: f32,
    viewport_height: f32,
    /// The resident cluster pages.
    pool: u64,
    meshlets: u64,
    /// Per page of the scene, its slot in `pool`.
    page_table: u64,
    meshes: u64,
    instances: u64,
    stats: u64,
    /// The cluster culls' status words, `cluster_groups` per pass, then as many for pass 1's
    /// list of what it leaves to pass 2 (issue #92).
    cluster_lookback: u64,
    cluster_groups: u32,
    /// The previous frame's pyramid (sampled-image index).
    prev_hzb_image: u32,
    work: u64,
    indirect: u64,
    /// The visible-cluster list: (instance, meshlet | flags) per listed cluster.
    visible: u64,
    visible_capacity: u32,
    /// Pre-exposure of the frame (see `crate::exposure`).
    exposure: f32,
    /// Illuminance of the sun in lux.
    sun_illuminance: f32,
    /// The sun disc's angular radius, radians: soft shadows (issue #54); 0 for hard ones.
    sun_angular_radius: f32,
    /// Per pass: the draw grid (x, y, 1) and the cluster count.
    clusters: u64,
    /// The fallback's indexed draws (0 on the mesh path).
    draws: u64,
    /// 64-bit status words of the instance cull's ordered appends.
    lookback: u64,
    /// Per pass, the list slots of the hardware-drawn clusters (from the front) and of the
    /// software-rasterised ones (from the back).
    raster: u64,
    target_width: u32,
    target_height: u32,
    /// Clusters with fewer pixels of bounding rectangle per triangle are rasterised in compute.
    sw_raster_area: f32,
    /// The frame index of the spatio-temporal noise (`noise.slang`): TAA's, modulo its jitter's period.
    noise_frame: u32,
    /// The previous frame's `draw_jitter`, `p00` and `p11`.
    prev_draw_jitter: [f32; 2],
    prev_p00: f32,
    prev_p11: f32,
    /// The root list: (instance, local cluster) per root the instance cull lists.
    roots: u64,
    /// A streamed scene's page needs (a float's bits per page), 0 otherwise.
    page_need: u64,
    /// The material table ([`GpuMaterial`] rows).
    materials: u64,
    /// The sunlight's colour at the scene (rgb; w unused).
    sun_color: [f32; 4],
    /// The scene's top-level acceleration structure (0: none, no shadow rays).
    tlas: u64,
    /// What a ray's hit reads to shade its triangle (`RtScene` in `meshlet.slang`, issue #50; 0:
    /// none).
    rt_scene: u64,
    /// With occlusion: instance cull 2's grid, then the instances pass 1 deferred (issue #38).
    deferred: u64,
    /// With cells: per cell of 64 instances, their bounding sphere (issue #38).
    cells: u64,
    /// With cells: the cell culls' grids, tickets and lists (`CELL_LIST_START`).
    cell_list: u64,
    /// With occlusion: the clusters pass 1 leaves to pass 2, (instance, meshlet | flags) in
    /// cull order (issue #92).
    rejects: u64,
    /// Slots in `rejects`.
    rejects_capacity: u32,
    /// The textures' footprint scale, 2^`MeshletRenderer::texture_lod_bias` (1 at the output's
    /// size).
    texture_lod_scale: f32,
    /// The movers' top-level acceleration structure, rebuilt every frame (0: none; #79).
    tlas_movers: u64,
    /// With skinned meshes (#165, #166): the skin pass's clusters and their vertices in the bind
    /// pose, from which the resolve projects their textures (0: none).
    skin_clusters: u64,
    skin_vertices: u64,
    /// This frame's joints' matrices (three rows each), which turn the textures' relief with the
    /// body.
    skin_joints: u64,
    /// The worlds of rays some mover is met by (`ray_worlds` of their templates): a ray of none
    /// skips the movers' structure, which it walks otherwise even when it can hit none of them
    /// (an authored city's 549 turning fans, 0.4 ms of its night's rays).
    movers_rays: u32,
    /// More switches than `flags` holds (`OPTION_*` in `meshlet.slang`): bit 0 the decals' mirror
    /// rays ([`MeshletRenderer::decal_mirrors`]).
    options: u32,
    /// The ground window (#197): min x, min z, max x, max z in the scene's frame, where the
    /// windowed ground draws no fragment (min > max: none).
    ground_window: [f32; 4],
    /// The planet the scene stands on (#220, [`MeshletScene::set_planet`]): the camera from its
    /// centre in world axes (xyz) and its height over the sea's level (w), metres.
    planet: [f32; 4],
    /// Its axis, north (xyz), and its radius at the sea's level, metres (w; 0: no planet).
    planet_axis: [f32; 4],
    /// Its latitude 0, longitude 0 (xyz).
    planet_meridian: [f32; 4],
    /// The sampled index of its colour map (x; `u32::MAX`: none), 1 when it has a sea (y), 1 when
    /// the map is its albedo from afar (z), its sea mask's index (w; `u32::MAX`: none).
    planet_map: [u32; 4],
    /// The lamps (D-065, [`MeshletScene::set_lamps`]) and how many (0: none), and the entries of
    /// their light lists ([`crate::lamps::lists`]), at [`LAMP_LISTS_OFFSET`] in their buffer.
    lamps: u64,
    lamp_count: u32,
    lamp_list_count: u32,
    lamp_lists: u64,
    /// The decals' grid record (D-074, `DecalGrid` in the shader), 0 without decals; the far
    /// street lamps' (#284, `FarLamps`) and this frame slot's shares of their light, 0 without.
    decals: u64,
    far_lamps: u64,
    far_shares: u64,
    /// Per instance, this frame's crossing of its ladder (D-075): a transient the instance culls
    /// write ("geometry/cull clears" writes its address), 0 in a scene without ladders.
    ladder: u64,
    /// Per instance slot, its fade's two sides (D-106, `InstanceFade`), 0 in a scene without.
    fades: u64,
    /// The light the heights seen from above leave this view (D-108 step 6,
    /// [`crate::height_light::HeightLight`]): the sampled indices of its light and of its view
    /// depth, both at half the view's resolution. Read with `OPTION_HEIGHT_LIGHT`.
    height_light: [u32; 2],
    /// The distance from which the shadow rays meet the far shadows' world (D-075 step 3,
    /// [`MeshletSceneBuilder::set_far_shadows`]), metres; 0: never.
    far_shadows: f32,
    /// The first of the frame's lamps ReSTIR DI lights where it runs
    /// ([`MeshletRenderer::lamp_restir_from`]): 0 every lamp, the resolve reading the low half of
    /// its lamp code as ReSTIR's denoised light ([`LampShadows::code`]); `u32::MAX` none.
    lamp_restir_from: u32,
    /// The grass map's cells (#300, [`MeshletRenderer::set_grass`]), 0 without grass; its corner
    /// (x, z) in the scene frame, a cell's side, the blades' reach, its cells along x and the
    /// blades' material row.
    grass: u64,
    grass_origin: [f32; 2],
    grass_cell: f32,
    grass_reach: f32,
    grass_width: u32,
    grass_row: u32,
    /// The wind over the grass: its way (x, z), its strength, the sway's time now (s); and the
    /// sway's time the frame before.
    grass_wind: [f32; 4],
    grass_wind_before: f32,
    grass_depth: u32,
    /// A debug view of a standard row's shading input (D-086, [`MeshletRenderer::show_input`]).
    show_input: u32,
    /// D-088's reference for the diffuse light ([`MeshletRenderer::gi_reference`]).
    gi_reference: u32,
    /// The frame's lamps of every region by columns round the camera (#386,
    /// [`crate::lamps::NearLamps`]): the `NearLamps` record at [`NEAR_LAMPS_OFFSET`] in the lamps'
    /// buffer; 0: none.
    near_lamps: u64,
    /// What a diffuse ray meets of a glow, times this ([`MeshletRenderer::ray_glow`]).
    ray_glow: f32,
    /// Whether a traced ray's back-face hit takes the probes' light
    /// ([`MeshletSceneBuilder::set_hollow_backs`]), 1, or black, 0.
    hollow_backs: u32,
    /// A shadow ring's draw (D-108): the movers' first instance, and the one after their last.
    ring_mover_first: u32,
    ring_mover_end: u32,
    /// The lamps' shadow atlas (D-108, `LampAtlasSet`), 0: none.
    lamp_atlas: u64,
    /// The reflection cubes (D-108, `CubeSet`), 0: none.
    reflection_cubes: u64,
    /// From this view's camera to the camera the shadow rings were drawn for: a cube's face reads
    /// the rings from elsewhere.
    ring_offset: [f32; 3],
    ring_offset_pad: u32,
    /// Relief (D-107): the view's march at most (low byte) and each light's (the next).
    relief_steps: u32,
    /// The level of detail it starts to fade at.
    relief_fade: f32,
    /// Every row's relief depth times this.
    relief_scale: f32,
    /// How much of its micro-shadow an occlusion map casts on direct light.
    micro_ao: f32,
}

/// `options`: the smooth rows' reflections come from the screen (`OPTION_SCREEN_REFLECTIONS`).
const OPTION_SCREEN_REFLECTIONS: u32 = 2;
/// Levels of the pyramid of the frame's nearest depth, at most.
const REFLECTION_DEPTH_LEVELS: u32 = 8;
/// Levels of the pyramid of the frame's colour.
const REFLECTION_COLOUR_LEVELS: u32 = 5;
/// `src_level` of a pyramid's level 0: it is read from the frame.
const PYRAMID_FROM_THE_FRAME: u32 = u32::MAX;
/// The chains of draws kept for the reflection cubes' faces, the last of [`RING_CHAINS`].
const CUBE_CHAINS: u64 = 6;
/// The LOD error a cube's face may show, texels.
const CUBE_LOD_ERROR: f32 = 2.0;

/// `options` of a reflection cube's face: it leaves out what moves (`OPTION_CUBE_FACE`).
const OPTION_CUBE_FACE: u32 = 1 << 20;
/// `options`: with no probes, a room's ambient light from its cube (`OPTION_CUBE_AMBIENT`).
const OPTION_CUBE_AMBIENT: u32 = 1 << 21;
/// `options`: the resolve's `diffuse_bounce` names the near light from the screen (`OPTION_SCREEN_GI`).
const OPTION_SCREEN_GI: u32 = 1 << 22;
/// `options`: with no probes, the open sky's light as the heights seen from above leave it
/// (D-108 step 6, `Frame::height_light`; `OPTION_HEIGHT_LIGHT`).
const OPTION_HEIGHT_LIGHT: u32 = 1 << 23;
/// `options`, with it: the street cubes' ambient light stays over it (`OPTION_HEIGHT_STREETS`).
const OPTION_HEIGHT_STREETS: u32 = 1 << 24;
/// `options`: rays test [`Visibility::fading`] instances stochastically against their D-106 drawn
/// share (D-110, `r.rays.fade`, `OPTION_FADE_RAYS`).
const OPTION_FADE_RAYS: u32 = 1 << 28;
/// The frame option: the cut-outs that grow fuller as they draw smaller do
/// ([`forge_core::material::UvMapping::fuller_far`], `r.cutouts.fuller`,
/// `OPTION_FULLER_CUTOUTS`).
const OPTION_FULLER_CUTOUTS: u32 = 1 << 29;
/// `options`, with the heights' light: it takes the street cubes' colour where one stands
/// (`OPTION_HEIGHT_COLOUR`, #420).
const OPTION_HEIGHT_COLOUR: u32 = 1 << 26;
/// `options`, with `OPTION_HEIGHT_COLOUR`: the heights' light keeps its own colour, the street
/// cubes lay none on it (`OPTION_HEIGHT_OWN_COLOUR`, #480).
const OPTION_HEIGHT_OWN_COLOUR: u32 = 1 << 31;
/// `options`, with the heights' light: a plant's own leaves and bark take it, read as their
/// crown's (`OPTION_HEIGHT_PLANTS`, #462).
const OPTION_HEIGHT_PLANTS: u32 = 1 << 30;
/// `options` of a shadow ring's draw: orthographic, its LOD by its texels (`OPTION_RING`).
const OPTION_RING: u32 = 1 << 16;
/// With [`OPTION_RING`]: it draws the movers, not the casters that stay.
const OPTION_RING_MOVERS: u32 = 1 << 17;
/// With [`OPTION_RING`]: a ring past the scene's far shadows, casting what the far rays meet.
const OPTION_RING_FAR: u32 = 1 << 18;
/// With [`OPTION_RING`]: orthographic, the LOD by its texels; without, a lamp's perspective.
const OPTION_RING_ORTHO: u32 = 1 << 19;
/// `Frame::options`: a ring's draw that is the heights seen from above (D-108 step 6): it leaves
/// out what the heights do not hold ([`Visibility::heights`]).
const OPTION_RING_HEIGHTS: u32 = 1 << 25;
/// `Frame::options`: a ring's draw that is the plants' tops seen from above (#418): what the
/// heights leave out, and nothing else.
const OPTION_RING_CROWNS: u32 = 1 << 27;
/// A frame's shadow-ring draws, at most: each has a frame block.
const RING_CHAINS: u64 = 96;

/// An instance record's bounding sphere, in the coordinates of [`CellPos::to_f64`].
fn record_bounds(record: &GpuInstance) -> (DVec3, f64) {
    let cell = IVec3::from_array(record.cell).as_dvec3() * f64::from(crate::cells::CELL_SIZE);
    (
        cell + Vec3::from_array(record.center).as_dvec3(),
        f64::from(record.radius),
    )
}

/// Where the counts of what did not fit lie among a cull's counters ([`FrameStats`]).
const RING_STAT_VISIBLE_OVERFLOW: usize = 6;
const RING_STAT_WORK_OVERFLOW: usize = 11;
/// How long after cluster pages last came in the rings' tiles are gone round, frames.
const RING_REFRESH_FRAMES: u32 = 900;

/// Mirrors `RingPush` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RingPush {
    frame: u64,
    set: u64,
    vis_image: u32,
    out_image: u32,
    width: u32,
    height: u32,
    depth_image: u32,
    pad: [u32; 3],
}

/// Mirrors `RingTracePush` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RingTracePush {
    view_z: [f32; 4],
    frame: u64,
    set: u64,
    vis_image: u32,
    penumbra_image: u32,
    normal_image: u32,
    view_z_image: u32,
    width: u32,
    height: u32,
    closest: u32,
    depth_image: u32,
}

/// What a frame's passes after the draw read of the shadow rings (D-108).
#[derive(Clone, Copy, Debug)]
pub struct RingFrame {
    /// The rings' composed layers, which this frame drew.
    composed: [ImageHandle; crate::shadow_rings::RING_COUNT],
    /// The `RingSet` the shading reads.
    set: u64,
    /// The lamps' atlas's composed layer, with the atlas on.
    atlas: Option<ImageHandle>,
    /// Where the draws' culls count, which a cube's draws share.
    stats: forge_gpu::BufferHandle,
    /// With movers, the frame's instance table and its cells.
    instances: Option<forge_gpu::BufferHandle>,
    /// See `instances`.
    cells: Option<forge_gpu::BufferHandle>,
    /// The heights seen from above, with their light on (D-108 step 6).
    heights: Option<crate::height_light::CityHeights>,
}

/// The sun's shadow rings as a pass of another module reads them (D-108 step 5, `ring_sun` in
/// `shadow_rings.slang`): the rings' `RingSet` record and their composed layers, which the pass
/// declares sampled ([`SunRings::declare`]).
#[derive(Clone, Copy, Debug)]
pub struct SunRings {
    /// The `RingSet` record's device address.
    pub set: u64,
    /// The composed layers this frame drew.
    pub layers: [ImageHandle; crate::shadow_rings::RING_COUNT],
}

impl SunRings {
    /// Declares the rings' layers sampled by `stages` in `builder`; nothing without rings.
    pub fn declare<'b, 'f>(
        rings: Option<Self>,
        builder: forge_gpu::PassBuilder<'b, 'f>,
        stages: vk::PipelineStageFlags2,
    ) -> forge_gpu::PassBuilder<'b, 'f> {
        let Some(r) = rings else {
            return builder;
        };
        r.layers.iter().fold(builder, |b, &image| {
            b.image(image, ImageAccess::Sampled(stages))
        })
    }

    /// The record's address for a pass's block; 0 without rings (`ring_sun` then sees the sun).
    pub fn address(rings: Option<Self>) -> u64 {
        rings.map_or(0, |r| r.set)
    }
}

/// The reflection cubes' light as a pass of another module reads it (D-108 step 5,
/// `cube_ambient_in` in `reflection_cubes.slang`): this frame's cube set and the atlas, which the
/// pass declares sampled.
#[derive(Clone, Copy, Debug)]
pub struct CubeLight {
    /// The `CubeSet` record's device address.
    pub set: u64,
    /// The cubes' atlas.
    pub atlas: ImageHandle,
}

impl RingFrame {
    /// What a pass of another module reads of the rings: see [`SunRings`].
    pub fn sun(&self) -> SunRings {
        SunRings {
            set: self.set,
            layers: self.composed,
        }
    }

    /// The heights seen from above this frame, with their light on (D-108 step 6).
    pub fn heights(&self) -> Option<crate::height_light::CityHeights> {
        self.heights
    }

    /// The lamps' shadow atlas's composed layer this frame, with the atlas on (D-108 step 2):
    /// what a pass that reads the frame record's atlas (`atlas_seen`) declares.
    pub fn lamp_atlas(&self) -> Option<ImageHandle> {
        self.atlas
    }
}

/// The view [`MeshletRenderer::resolve_view`] shades.
#[derive(Clone, Copy)]
struct ResolveView<'f> {
    /// Its frame block's address.
    frame: u64,
    /// Its tile lists and their dispatches.
    tiles: &'f [GraphBuffer; 2],
    /// The camera's: with the reflections' pass, the hashes and the texture feedback.
    camera: bool,
    /// `tiles` as this frame's graph knows them, where several views use the same ones.
    imported: Option<[forge_gpu::BufferHandle; 2]>,
    /// The lamps' atlas the view's shading reads, where it is not the camera's.
    atlas: Option<ImageHandle>,
    /// The cubes' atlas, whose diffuse level a face's shading reads.
    cube_light: Option<ImageHandle>,
    /// The light the heights seen from above leave the view (D-108 step 6), which its block names.
    height_light: Option<crate::height_light::HeightLightImages>,
}

/// How far the camera's height may stand from the closed crowns' floor before the floor moves,
/// metres (D-123), and the step it then moves to: half floats hold a crown's height to 12 cm
/// within 256 m of their floor.
const CLOSED_FLOOR_REACH: f64 = 96.0;
const CLOSED_FLOOR_STEP: f64 = 64.0;

/// The heights seen from above on the GPU (D-108 step 6), made when first asked for
/// ([`MeshletRenderer::enable_height_light`]).
struct HeightsGpu {
    /// The levels: the static casters' highest point in each texel, tiles wrapped.
    levels: Vec<GraphImage>,
    /// The plants' tops (#418), one level as the fine one: what the heights leave out.
    crowns: GraphImage,
    /// The plants' undersides (D-123): that level drawn from below.
    undersides: GraphImage,
    /// The crowns closed (D-123): a crown's top and its underside, its holes filled, laid out as
    /// `crowns`, in metres over `closed_floor`.
    closed: GraphImage,
    /// The height the closed crowns' values are kept over, in the scene's frame: they are half
    /// floats, a few centimetres fine within a hundred metres of it. NaN: not chosen yet.
    closed_floor: Cell<f64>,
    /// The closed crowns are all to be made again: new, their floor moved, or tiles were drawn
    /// while they were off.
    close_all: Cell<bool>,
    /// The levels' tiles' highest points and the frame's ceiling (D-123).
    tops: GraphBuffer,
    /// The pyramids of highest points (D-124): the two levels', and the closed crowns' (their
    /// highest top and lowest underside).
    pyramids: [GraphImage; crate::shadow_rings::HEIGHT_LEVELS],
    closed_pyramid: GraphImage,
    /// The pyramids hold what the levels do: not when they are new, or a frame went by without
    /// the walk.
    pyramids_made: Cell<bool>,
    /// Per frame slot, the `HeightSet` the marches read.
    sets: Vec<Buffer>,
    /// The passes that gather the light against them.
    light: crate::height_light::HeightLight,
}

/// Declares what a view's shading reads of the reflection cubes' atlas: a face's, the diffuse level
/// only, which no face writes.
fn reads_cubes<'b, 'f>(
    builder: forge_gpu::PassBuilder<'b, 'f>,
    camera: Option<ImageHandle>,
    face: Option<ImageHandle>,
) -> forge_gpu::PassBuilder<'b, 'f> {
    let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
    match (camera, face) {
        (Some(atlas), _) => builder.image(atlas, ImageAccess::Sampled(compute)),
        (_, Some(atlas)) => builder.image_mip(
            atlas,
            crate::reflection_cubes::CUBE_LEVELS - 1,
            ImageAccess::Sampled(compute),
        ),
        _ => builder,
    }
}

/// Declares what a view's shading reads of the light the heights leave it (D-108 step 6).
fn reads_height_light<'b, 'f>(
    builder: forge_gpu::PassBuilder<'b, 'f>,
    light: Option<crate::height_light::HeightLightImages>,
) -> forge_gpu::PassBuilder<'b, 'f> {
    let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
    match light {
        Some(l) => builder
            .image(l.light, ImageAccess::Sampled(compute))
            .image(l.z, ImageAccess::Sampled(compute)),
        None => builder,
    }
}

/// Mirrors `CubeFacePush` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CubeFacePush {
    frame: u64,
    sky: u64,
    colour_image: u32,
    vis_image: u32,
    atlas_image: u32,
    face: u32,
    tile: [u32; 2],
    pad: [u32; 2],
}

/// Mirrors `CubePush` of `cube_prefilter_main` and `cube_diffuse_main` in
/// `reflection_pyramid.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CubePrefilterPush {
    src_image: u32,
    dst_image: u32,
    level: u32,
    side: u32,
    tile: [u32; 2],
    /// The diffuse level's: a [`crate::reflection_cubes::CubeRound`].
    round: u32,
    pad: u32,
    /// The diffuse level's: this frame's `CubeSet`, where the tile's cube and its openings are.
    cubes: u64,
    /// The diffuse level's: the sky's irradiance, to hold the sky an opening shows to the mean
    /// over the half-space it faces (#460), or 0 for the sky as the cube's point sees it.
    sky: u64,
}

/// What the reflection cubes add (D-108, step 3).
struct ReflectionCubes {
    /// The octahedral tiles, `RGBA16F`, their mips the roughness.
    atlas: GraphImage,
    /// Per frame slot, the table the shading reads.
    sets: Vec<Buffer>,
    /// The tile lists of a face's resolve.
    tiles: [GraphBuffer; 2],
    /// A face's light into its part of a tile.
    face: Pipeline,
    /// A tile's mips, but the last.
    prefilter: Pipeline,
    /// A tile's last mip, its diffuse light, settled as its round asks.
    diffuse: Pipeline,
}

/// What the screen's reflections add to the renderer (D-108, step 3).
struct ScreenReflections {
    /// `reflections_screen_main`.
    reflections: Pipeline,
    /// A level of the frame's nearest depth.
    depth: Pipeline,
    /// A level of the frame's colour.
    colour: Pipeline,
}

/// D-108's shadow rings on the GPU, made when first asked for
/// ([`MeshletRenderer::enable_shadow_rings`]).
struct ShadowRingsGpu {
    /// The casters that stay, tiles wrapped.
    statics: Vec<GraphImage>,
    /// What the shading reads: the static layer unwrapped, the movers over it.
    composed: Vec<GraphImage>,
    /// Per frame slot, the draws' frame blocks.
    blocks: Vec<Buffer>,
    /// Per frame slot, the `RingSet` the shading reads.
    sets: Vec<Buffer>,
    /// Per frame slot, where each draw's culls count: read back for what did not fit.
    stats: Vec<GraphBuffer>,
    solid: Pipeline,
    cutouts: Pipeline,
    sample: Pipeline,
    /// What the sun's denoisers read, from the rings (`sun_shadow_ring_trace_main`).
    trace: Pipeline,
    /// The lamps' atlas (D-108): the casters that stay, and that layer with the movers over it.
    atlas_static: GraphImage,
    atlas_composed: GraphImage,
    /// Per frame slot, the table the shading reads (`LampAtlasSet`).
    atlas_sets: Vec<Buffer>,
    /// The lamps' passes through the atlas: `lamp_rays_atlas_main`, the filter and the spread.
    lamp_passes: [Pipeline; 3],
}

/// The transients one frame's ring draws share, one after the other.
#[derive(Clone, Copy)]
struct RingIo {
    work: forge_gpu::BufferHandle,
    roots: forge_gpu::BufferHandle,
    cluster_lookback: forge_gpu::BufferHandle,
    lookback: forge_gpu::BufferHandle,
    indirect: forge_gpu::BufferHandle,
    clusters: forge_gpu::BufferHandle,
    cell_list: Option<forge_gpu::BufferHandle>,
    draws: Option<forge_gpu::BufferHandle>,
    visible: forge_gpu::BufferHandle,
    raster: forge_gpu::BufferHandle,
    stats: forge_gpu::BufferHandle,
    pool: forge_gpu::BufferHandle,
    page_table: forge_gpu::BufferHandle,
    instances: Option<forge_gpu::BufferHandle>,
    cells: Option<forge_gpu::BufferHandle>,
}

impl RingIo {
    /// The transients: every frame's bracket passes hold them all, so that how many draws a frame
    /// makes doesn't change how they are laid out in memory.
    fn transients(&self) -> impl Iterator<Item = forge_gpu::BufferHandle> {
        [
            Some(self.work),
            Some(self.roots),
            Some(self.cluster_lookback),
            Some(self.lookback),
            Some(self.indirect),
            Some(self.clusters),
            self.cell_list,
            self.draws,
            Some(self.visible),
            Some(self.raster),
        ]
        .into_iter()
        .flatten()
    }
}

/// One draw of a ring: its block, where it goes, and whether that starts cleared.
struct RingChain {
    block: GpuFrame,
    index: u64,
    target: ImageHandle,
    rect: vk::Rect2D,
    clear: bool,
    /// The target's side, texels.
    area: u32,
    /// With a reflection cube's face: its visibility target, drawn with the camera's pipelines.
    capture: Option<ImageHandle>,
}

/// Where a frame slot's light lists start in its lamps' buffer, bytes: after the lamps.
const LAMP_LISTS_OFFSET: u64 =
    (crate::lamps::LAMP_CAPACITY * std::mem::size_of::<crate::lamps::GpuLamp>()) as u64;

/// Where a frame slot's grid of lamps by columns starts in its lamps' buffer (#386): its record,
/// its columns, then its lists, after the light lists.
const NEAR_LAMPS_OFFSET: u64 = LAMP_LISTS_OFFSET + (crate::lamps::MAX_LIST * 8) as u64;

/// Room for the grid's columns and lists: the columns' 8 KiB, and some 250,000 entries (every
/// lamp over a quarter of the grid). A larger grid is left out: every lamp is weighed, as before.
const NEAR_LAMPS_BYTES: u64 = 1 << 20;

/// The far street lamps' buffers (#284): their grid, the record the frame points at, and their
/// shares of their light a frame slot.
struct FarLampBuffers {
    far: crate::lamps::FarLamps,
    _tables: Buffer,
    record: Buffer,
    shares: Vec<Buffer>,
}

impl FarLampBuffers {
    /// `far`'s grid on the GPU, the record the frame points at, and a buffer a frame slot of
    /// their shares of their light (#284).
    fn new(device: &Arc<Device>, far: crate::lamps::FarLamps) -> Result<Self> {
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let mut bytes = Vec::new();
        let columns = &far.columns;
        let slots = crate::columns::place(&mut bytes, bytemuck::cast_slice(&columns.slots));
        let indices = crate::columns::place(&mut bytes, bytemuck::cast_slice(&columns.indices));
        let lamps = crate::columns::place(&mut bytes, bytemuck::cast_slice(&far.lamps));
        let tables =
            device.create_buffer_with_data(&bytes, usage, MemoryCategory::Geometry, "far lamps")?;
        let base = tables.address();
        let grid = crate::lamps::GpuFarLamps {
            slots: base + slots,
            indices: base + indices,
            lamps: base + lamps,
            slot_mask: columns.mask,
            cell: crate::lamps::FAR_CELL,
            count: far.len() as u32,
            pad: 0,
        };
        let record = device.create_buffer_with_data(
            bytemuck::bytes_of(&grid),
            usage,
            MemoryCategory::Geometry,
            "far lamp grid",
        )?;
        let shares = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                let buffer = device.create_buffer(BufferDesc {
                    size: (far.len() * 4).max(16) as u64,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("far lamp shares {i}"),
                })?;
                buffer.write(0, &vec![0.0_f32; far.len()]);
                Ok(buffer)
            })
            .collect::<Result<Vec<_>>>()?;
        tracing::info!(
            lamps = far.len(),
            entries = columns.indices.len(),
            "the street lamps lit beyond the frame's set"
        );
        Ok(Self {
            far,
            _tables: tables,
            record,
            shares,
        })
    }
}

const _: () = assert!(std::mem::offset_of!(GpuFrame, ground_window) % 16 == 0);

const _: () = assert!(std::mem::offset_of!(GpuFrame, sun_color) % 16 == 0);
const _: () = assert!(std::mem::offset_of!(GpuFrame, grass_wind) % 16 == 0);
// Both passes' blocks share one buffer at this stride.
const _: () = assert!(std::mem::size_of::<GpuFrame>() as u64 <= FRAME_BLOCK_STRIDE);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Push {
    frame: u64,
    /// The software rasteriser's samples, and the target width again (a pixel reaches
    /// them without a load through `frame`).
    vis64: u64,
    target_width: u32,
    /// Software raster: sampled-image indices of the hardware's depth and visibility buffer.
    depth_image: u32,
    vis_image: u32,
    pad: u32,
}

/// Mirrors `CellBoundsPush` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CellBoundsPush {
    instances: u64,
    cells: u64,
    count: u32,
    /// The first cell of the dispatch: 0, or the movers' first (#79).
    first_cell: u32,
}

/// Mirrors `ThinMaskPush` in `meshlet.slang` (D-117).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ThinMaskPush {
    frame: u64,
    visibility: u32,
    mask: u32,
    width: u32,
    height: u32,
}

/// Mirrors `MoverMotion` in `meshlet.slang` (#79).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuMoverMotion {
    relative_from_clip: [f32; 16],
    previous_from_relative: [f32; 16],
    frame: u64,
    previous: u64,
    visibility: u32,
    depth: u32,
    motion: u32,
    first: u32,
    count: u32,
    width: u32,
    height: u32,
    jitter: [f32; 2],
    /// The scene has skinned meshes (#165): their pixels move as their vertices did.
    skinned: u32,
    /// The skin pass's clusters (`SkinCluster`) and the frame before's skinned positions.
    skin_clusters: u64,
    skin_previous: u64,
    pad: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<GpuMoverMotion>() == 208);

/// Mirrors `ResolvePush` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ResolvePush {
    frame: u64,
    /// Per class, `tile_capacity` tiles (x | y << 16) that show it.
    tiles: u64,
    /// Per class: its dispatch (`TILE_GROUPS_X`, rows, 1) and its tile count.
    class_args: u64,
    vis_image: u32,
    color_image: u32,
    width: u32,
    height: u32,
    /// What the resolve takes the lamps' shadows from (D-065, [`LampShadows::code`]): the sampled
    /// index of their filtered share of their light, the same with the top bit set for ReSTIR's
    /// light, or `u32::MAX`: the resolve traces their rays.
    lamp_share: u32,
    /// Sampled index of D-088's traced diffuse bounce ([`AmbientLight::diffuse_bounce`]), or
    /// `u32::MAX`: the probes' light.
    diffuse_bounce: u32,
    /// Written to the empty pixels where its alpha is ≥ 0; else they are left for the sky.
    background: [f32; 4],
    /// The sky's irradiance coefficients (`sh.slang`, issue #47), or 0: space's constant fill.
    sky: u64,
    /// Sampled index of the ambient occlusion scaling the sky's light (issue #48), or `u32::MAX`.
    /// The mirror rays' pass ("shading/reflections"), which reads no occlusion, takes the storage
    /// index of the frame's motion vectors there instead, which it moves towards the reflections
    /// ([`crate::ReflectionHistoryFrame::motion`]), or `u32::MAX`.
    ao_image: u32,
    /// Storage index of the mirror rays' requests (direction, weight; issue #52), their colour
    /// `height` rows below, or `u32::MAX`.
    request_image: u32,
    /// The probes' `ProbeField` (`probes.slang`, issue #53), or 0: the sky's irradiance.
    probes: u64,
    /// The shore's `ShoreGround` block (issue #105: the wet sand), or 0: dry ground.
    shore: u64,
    /// The clouds' shadow map's frame (#145, [`crate::CloudShadow`]): its first corner (world
    /// x, z), 1 / the metres it spans, 0.
    cloud_frame: [f32; 4],
    /// Its sampled index (r32f: the sun's share through the clouds), or `u32::MAX`.
    cloud_shadow: u32,
    /// Sampled index of SIGMA's denoised sun shadow (#172, [`AmbientLight::sun_shadow`]), or
    /// `u32::MAX`: the resolve traces its own ray.
    sun_shadow: u32,
    /// The mirror rays' `ReflectionHistory` block (#176, [`AmbientLight::reflection_history`]),
    /// or 0: each frame's ray alone.
    reflection_history: u64,
}

const _: () = assert!(std::mem::size_of::<ResolvePush>() == 128);

/// Mirrors `SunShadowPush` in `meshlet.slang` (#172).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SunShadowPush {
    /// The view matrix's third row: camera-relative metres to view z.
    view_z: [f32; 4],
    frame: u64,
    vis_image: u32,
    penumbra_image: u32,
    normal_image: u32,
    view_z_image: u32,
    width: u32,
    height: u32,
    tan_radius: f32,
    closest: u32,
    pad: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<SunShadowPush>() == 64);

/// Mirrors `DiffuseTracePush` in `meshlet.slang` (D-088).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DiffuseTracePush {
    /// The view matrix's third row: camera-relative metres to view z.
    view_z: [f32; 4],
    /// REBLUR's normalisation of the rays' lengths; w unused.
    hit_distance: [f32; 4],
    frame: u64,
    sky: u64,
    probes: u64,
    /// D-088's surface cache, or 0: the probes' light at the hits.
    cache: u64,
    vis_image: u32,
    bounce_image: u32,
    width: u32,
    height: u32,
    /// NVIDIA's SHaRC in the cache's place ([`crate::Sharc`]), or 0.
    sharc: u64,
    /// NVIDIA's NRC in the cache's place ([`crate::NrcCache`]), or 0.
    nrc: u64,
}

const _: () = assert!(std::mem::size_of::<DiffuseTracePush>() == 96);

/// The bytes of `gi/trace`'s push block, for its builds in `sharc.slang` ([`crate::Sharc`]) and
/// `nrc.slang` ([`crate::NrcCache`]).
pub(crate) const DIFFUSE_TRACE_PUSH_BYTES: usize = std::mem::size_of::<DiffuseTracePush>();

/// What [`MeshletRenderer::trace_diffuse`] writes for NVIDIA's REBLUR
/// ([`crate::DiffuseDenoiser`]).
#[derive(Clone, Copy, Debug)]
pub struct DiffuseForDenoiser {
    /// The third row of the view matrix the denoiser is given
    /// ([`crate::SunShadowDenoiser::view_z_row`]).
    pub view_z: Vec4,
    /// Its normalisation of the rays' lengths ([`crate::diffuse_bounce::HIT_DISTANCE`]).
    pub hit_distance: [f32; 3],
}

impl DiffuseForDenoiser {
    /// Nothing but the rays: every pixel's own, read by the resolve as traced.
    fn none() -> ([f32; 4], [f32; 4]) {
        ([0.0; 4], [1.0, 0.0, 1.0, 0.0])
    }
}

/// Mirrors `LampShadowPush` in `meshlet.slang` (D-065): the lamps' rays and their filter.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LampShadowPush {
    frame: u64,
    /// The probes' `ProbeField`, as the resolve has it (its regions are the lamps' places), or 0.
    probes: u64,
    vis_image: u32,
    /// Storage for the rays, sampled for the filter: the share per channel and the luminance.
    ratio_image: u32,
    /// Likewise: the surface relative to the camera and its region's tag.
    surface_image: u32,
    /// Likewise: its normal, octahedral.
    normal_image: u32,
    /// Storage: the filtered share, which the resolve reads.
    share_image: u32,
    width: u32,
    height: u32,
    /// 1: ReSTIR DI runs; the rays leave its lamps out (the street lamps, or with the frame's
    /// `lamp_restir_from` those past the nearest).
    skip_outside: u32,
}

const _: () = assert!(std::mem::size_of::<LampShadowPush>() == 48);

/// SIGMA's inputs, which [`MeshletRenderer::trace_sun_shadow`] writes (#172): transients of the
/// frame in the formats `forge_gpu::nrd` names.
#[derive(Clone, Copy, Debug)]
pub struct SunShadowRays {
    /// The penumbra's radius where the ray met an occluder ([`forge_gpu::nrd::PENUMBRA_FORMAT`]).
    pub penumbra: ImageHandle,
    /// The surface's normal ([`forge_gpu::nrd::NORMAL_ROUGHNESS_FORMAT`]).
    pub normal_roughness: ImageHandle,
    /// The view depth ([`forge_gpu::nrd::VIEW_Z_FORMAT`]).
    pub view_z: ImageHandle,
}

/// Mirrors `RequestedRaysPush` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RequestedRaysPush {
    inv_view_proj: [f32; 16],
    frame: u64,
    sky: u64,
    probes: u64,
    mirror_image: u32,
    sun_image: u32,
    depth_image: u32,
    color_image: u32,
    width: u32,
    height: u32,
    probe_base: u32,
    _pad: u32,
}

const _: () = assert!(std::mem::size_of::<RequestedRaysPush>() == 120);

/// The rays a pass drawn after the resolve asks for ([`MeshletRenderer::trace_requested`],
/// issue #105), per pixel. Both images are `R16G16B16A16_SFLOAT` and hold zero where the pass
/// asks no ray.
#[derive(Clone, Copy, Debug)]
pub struct RayRequests {
    /// The mirror rays: the direction (xyz, the scene frame's axes) and the weight of what the
    /// ray meets in place of the sky the pass reflected (w).
    pub mirror: ImageHandle,
    /// The shadow rays: the share of the pixel's colour the sun lights, which a ray blocked on
    /// its way to the sun takes away (rgb), and 1 (w).
    pub sun: ImageHandle,
    /// The depth the pass wrote, which places each ray's start.
    pub depth: ImageHandle,
    /// The drawing camera's view-projection, camera-relative (jitter included).
    pub view_proj: Mat4,
    /// D-109: true when the requesting pass (`glass/draw`) used probes for its indoor base
    /// reflection instead of the open sky, so `trace_requested` replaces the same base term.
    pub probe_base: bool,
}

/// What lights the resolve besides the sun (issues #47, #48, #53).
#[derive(Clone, Copy, Debug, Default)]
pub struct AmbientLight {
    /// The sky's irradiance; `None` keeps space's constant fill.
    pub sky: Option<SkyLight>,
    /// Ambient occlusion ([`crate::Gtao`]: r32f, the frame's size) scaling the sky's light.
    pub occlusion: Option<ImageHandle>,
    /// Under a sky, the probes' light ([`crate::Probes::update`]) in place of the sky's
    /// irradiance, on the pixels and on what the mirror rays meet.
    pub probes: Option<ProbeLight>,
    /// The shore (issue #105, [`crate::WaterSurface::wet_ground`]): the layered ground is wet
    /// where the swash ran up.
    pub wet_ground: Option<WetGround>,
    /// This frame's movers (#79, [`DrawTargets::movers`]), which the rays may meet.
    pub movers: Option<MoversFrame>,
    /// The clouds' shadow on the sun's light (#145, [`crate::Clouds::shadow`]); `None`: none.
    pub clouds: Option<crate::CloudShadow>,
    /// The sun's shadow NVIDIA's SIGMA denoised (#172, [`crate::SunShadowDenoiser`]), read in
    /// place of the resolve's own ray; `None`: the ray, as before.
    pub sun_shadow: Option<ImageHandle>,
    /// D-088's diffuse bounce traced per pixel ([`MeshletRenderer::trace_diffuse`]), read in place
    /// of the probes' light, under the occlusion's contacts; `None`: the probes' light, as before.
    pub diffuse_bounce: Option<ImageHandle>,
    /// The mirror rays' history (#176, D-050, [`crate::ReflectionHistory::frame`]): the rays'
    /// light settled over the frames; `None`: each frame's ray alone, as before.
    pub reflection_history: Option<crate::ReflectionHistoryFrame>,
    /// Where the lamps' shadows come from (D-065). The default: the resolve traces the lamps'
    /// rays itself, as before their filter.
    pub lamp_shadows: LampShadows,
}

/// What the resolve lights a pixel's lamps with (D-065, [`AmbientLight::lamp_shadows`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct LampShadows {
    /// The share of the lamps' light that reaches each pixel, filtered over its neighbours
    /// ([`MeshletRenderer::lamp_shadows`]): every lamp of the pixel's place unshadowed, times it.
    /// `None`: the resolve traces their rays.
    pub share: Option<ImageHandle>,
    /// The lamps' light on each pixel by ReSTIR DI ([`crate::LampRestir`]): one sample's light in
    /// lux and the lamp it came from, whose highlight the resolve adds. Of the street lamps alone
    /// (the others the share's or their rays'), or with `restir_all` of every lamp (D-065's
    /// comparison). With `restir_diffuse`, the highlight denoised in its place (#372); with
    /// [`MeshletRenderer::lamp_restir_from`] past the nearest lamps, their light packed
    /// ([`crate::LampRestir::pack`]) beside `share`.
    pub restir: Option<ImageHandle>,
    /// ReSTIR lights every lamp, not only the street lamps.
    pub restir_all: bool,
    /// With `restir_all`, ReSTIR's diffuse light denoised (#372, by its own
    /// [`crate::LampDenoiser`]): the lux over [`crate::restir::DENOISE_SCALE`] in YCoCg, which
    /// the resolve takes for the lamps' diffuse light; `restir` is then their highlight denoised,
    /// over the surface's directional albedo. `None`: the sample's light alone.
    pub restir_diffuse: Option<ImageHandle>,
}

impl LampShadows {
    /// The images the resolve samples.
    pub fn images(self) -> impl Iterator<Item = ImageHandle> {
        self.share
            .into_iter()
            .chain(self.restir)
            .chain(self.restir_diffuse)
    }

    /// How the resolve's push names them (`lamps_at`): ReSTIR's sampled index in the high half
    /// (0xFFFF: none); in the low half the share's (0xFFFF: the lamps' own rays), or where ReSTIR
    /// lights every lamp (`restir_all`, the frame's `lamp_restir_from` 0) its denoised diffuse
    /// light's (0xFFFF: the sample's own), the high half then its denoised highlight; ReSTIR's past
    /// the nearest lamps keeps the share in the low half, its packed light in the high.
    fn code(self, sampled: impl Fn(ImageHandle) -> u32) -> u32 {
        let index = |image| {
            let i = sampled(image);
            debug_assert!(i < 0xFFFE, "a sampled index past 16 bits");
            i
        };
        let low = if self.restir_all {
            self.restir_diffuse.map_or(0xFFFF, index)
        } else {
            self.share.map_or(0xFFFF, index)
        };
        let high = self.restir.map_or(0xFFFF, index);
        high << 16 | low
    }
}

/// Width of a shading class's dispatch in workgroups (`TILE_GROUPS_X` in `meshlet.slang`):
/// it grows in rows, so a class can hold more tiles than one dimension of a grid allows.
const TILE_GROUPS_X: u32 = 64;

/// Shading classes: one resolve pipeline each (`MATERIAL_CLASSES` in `meshlet.slang`).
const MATERIAL_CLASSES: usize = ShadingClass::ALL.len();
/// Tile lists: one per class, then the smooth rows' for the mirror rays (`REFLECTION_LIST` in
/// `meshlet.slang`, issue #52).
const TILE_LISTS: usize = MATERIAL_CLASSES + 1;
const REFLECTION_LIST: u64 = MATERIAL_CLASSES as u64;

/// The shading tiles of a target: 8 × 8 pixels each.
fn tile_count(extent: vk::Extent2D) -> u32 {
    extent.width.div_ceil(8) * extent.height.div_ceil(8)
}

/// The tile lists (every list can hold every tile) and their dispatches.
fn create_shading_tiles(device: &Arc<Device>, extent: vk::Extent2D) -> Result<[GraphBuffer; 2]> {
    let tiles = device.create_buffer(BufferDesc {
        size: TILE_LISTS as u64 * u64::from(tile_count(extent)) * 4,
        usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        location: MemoryLocation::GpuOnly,
        category: MemoryCategory::Work,
        name: "shading tiles",
    })?;
    let args = device.create_buffer(BufferDesc {
        size: TILE_LISTS as u64 * 16,
        usage: vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::INDIRECT_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST,
        location: MemoryLocation::GpuOnly,
        category: MemoryCategory::Work,
        name: "shading class dispatches",
    })?;
    Ok([GraphBuffer::new(tiles), GraphBuffer::new(args)])
}

/// Slots the list of what pass 1 leaves to pass 2 starts with per frame slot (512 KiB; the
/// city's views leave 80–160 k, the bench's side view 330 k). What does not fit, pass 2 walks
/// again from pass 1's work items (issue #92), and [`MeshletRenderer::begin_frame`] grows it.
const REJECTS_INITIAL_CAPACITY: u32 = 1 << 16;
/// Most slots it grows to (32 MiB per frame slot). A dense yard of leaf cards leaves 1.8 M
/// (#333): past 1 M, pass 2 walked pass 1's work items again, 3.2 times the cull of the
/// village's forest view (579 k forced over a lower bound: 0.149 → 0.479 ms).
const REJECTS_MAX_CAPACITY: u32 = 1 << 22;

/// Slots the visible-cluster list starts with per frame slot, both passes together (512 KiB;
/// the LOD views of both demos list 8–15 k clusters). The cluster cull drops and counts what
/// does not fit (`FrameStats::visible_overflow`) and [`MeshletRenderer::begin_frame`] grows
/// the list from that count.
pub const VISIBLE_INITIAL_CAPACITY: u32 = 1 << 16;

/// Most slots the list can grow to: the visibility id keeps 7 bits for the triangle
/// (`slot << 7 | triangle`) and its top bit for the grass blades (#300), the slot has the other 24
/// (128 MiB of list per frame slot).
pub const VISIBLE_MAX_CAPACITY: u32 = 1 << (32 - 7 - 1);
const _: () = assert!(VISIBLE_INITIAL_CAPACITY <= VISIBLE_MAX_CAPACITY);

/// The list size after a frame that wanted `wanted` slots: unchanged while they fit, else the
/// next power of two above one and a half times the demand (so a slowly rising demand does
/// not regrow every few frames), at most `max`. It never shrinks.
fn grown_capacity(current: u32, wanted: u64, max: u32) -> u32 {
    if wanted <= u64::from(current) {
        return current;
    }
    let target = (wanted + wanted / 2)
        .next_power_of_two()
        .min(u64::from(max));
    target.max(u64::from(current)) as u32
}

/// [`SwRaster::Auto`]'s decision after a frame with `dense_triangles`, from its state `on`:
/// on from [`SW_RASTER_AUTO_ON`], off below [`SW_RASTER_AUTO_OFF`], unchanged between the
/// two, so that a demand near one threshold does not flip it every frame.
fn software_worth_it(on: bool, dense_triangles: u32) -> bool {
    if on {
        dense_triangles >= SW_RASTER_AUTO_OFF
    } else {
        dense_triangles >= SW_RASTER_AUTO_ON
    }
}

/// Bytes of one `VkDrawIndexedIndirectCommand`.
const DRAW_COMMAND_BYTES: u32 = 20;

/// The cluster arguments at the start of a frame (`Frame::clusters`): per pass, the hardware
/// draw grid and its count, the software raster grid and its count, the merge's draw
/// (vertex and instance counts written by the cull) and the cut-outs' raster grid and its
/// count (#265), all empty; then the culls' tickets.
const CLUSTER_ARGS_START: [u32; 34] = [
    0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 1, 0, // pass 1 (or the single pass)
    0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 1, 0, // pass 2
    0, 0, // tickets
];
/// Bytes of one pass's cluster arguments (`CLUSTER_PASS_WORDS` in the shader).
const CLUSTER_ARGS_PASS_BYTES: u64 = 64;
/// Where the cut-outs' raster grid lies in a pass's cluster arguments (#265).
const CLUSTER_ARGS_CUTOUT_BYTES: u64 = 48;

/// `Frame::indirect` at the start of a frame: the cluster cull's grid (x, y, 1, items), the
/// instance cull's ticket, its work items and roots, a spare word; then pass 2's grid over
/// both segments, segment 2's work items and roots and instance cull 2's ticket
/// (`INDIRECT_PASS2` in the shader, issue #38).
const INDIRECT_START: [u32; 16] = [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];
/// Byte offset of pass 2's cluster cull grid in `Frame::indirect`.
const INDIRECT_PASS2_BYTES: u64 = 32;
/// The head of `Frame::deferred`, empty: instance cull 2's grid (x, y, 1, count), how many
/// instances instance cull 1 deferred and how many cells cell cull 2 opened (listed after
/// them, issue #38), two spare words (`DEFERRED_LIST` in the shader).
const DEFERRED_GRID_START: [u32; 8] = [0, 0, 1, 0, 0, 0, 0, 0];
/// The instance culls' runs of status words: instance cull 1's work, the instances it
/// deferred, instance cull 2's work, then the cell culls': cell cull 1's listed and deferred
/// cells, the cells cell cull 2 opens (issue #38).
const LOOKBACK_RUNS: u64 = 5;

/// The instances a frame's per-instance transients (the instance culls' status words, the
/// deferred instances) are sized for: the scene's, rounded up to a multiple of this.
const TRANSIENT_INSTANCES_STEP: u32 = 1024;

/// Instances the frame's per-instance transients hold room for: the scene's rounded up, so a
/// scene swapped for one a few instances larger or smaller keeps the graph's layout (#220: the
/// planet's tiles, cut again as the camera flies, relaid the transient heap at every swap).
fn transient_instances(count: u32) -> u64 {
    u64::from(count.max(1).next_multiple_of(TRANSIENT_INSTANCES_STEP))
}

/// `Frame::cell_list` at the start of a frame (issue #38): instance cull 1's grid (x, y, 1,
/// listed cells), cell cull 2's grid over the deferred cells, the two cell culls' tickets, two
/// spare words; the lists follow (`CELL_LIST` in the shader).
const CELL_LIST_START: [u32; 12] = [0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0];
/// Byte offset of cell cull 2's grid in `Frame::cell_list`.
const CELL_GRID2_BYTES: u64 = 16;
/// Words of `Frame::cell_list` before the lists.
const CELL_LIST_WORDS: u64 = 12;

/// Default of [`DrawParams::sw_raster_area`].
pub const SW_RASTER_DEFAULT_AREA: f32 = 2.0;
/// Largest cluster the software rasteriser takes, in pixels across its bounding rectangle
/// (`SW_RASTER_MAX_PX` in the shader): its integer edge functions take triangles up to 96
/// pixels across (`SW_RASTER_MAX_EXTENT`), and the rectangle bounds the triangles.
pub const SW_RASTER_MAX_PX: f32 = 64.0;

/// How the clusters that survive culling reach the rasteriser. Both paths share the compute
/// culling and its compacted list of visible clusters, so they produce the same pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryPath {
    /// One mesh workgroup per listed cluster (`VK_EXT_mesh_shader`).
    MeshShader,
    /// One indexed draw per listed cluster through `vkCmdDrawIndexedIndirectCount`, the
    /// cooked one-byte triangle lists as the index buffer (GPUs without mesh shaders).
    IndirectCount,
}

impl GeometryPath {
    /// Name for displays.
    pub fn name(self) -> &'static str {
        match self {
            Self::MeshShader => "mesh shaders",
            Self::IndirectCount => "indirect-count fallback",
        }
    }
}

/// What a frame's draw leaves behind for the passes after it.
#[derive(Clone, Copy, Debug)]
pub struct DrawTargets {
    /// The depth buffer (a transient), `D32_SFLOAT`.
    pub depth: ImageHandle,
    /// The visibility buffer (a transient), `R32_UINT`: `visible_slot << 7 | triangle`, or
    /// `u32::MAX` where nothing was drawn (see `forge_render::visibility`).
    pub visibility: ImageHandle,
    /// The visible-cluster list the ids index (this frame slot's): `(instance, meshlet | flags)`
    /// per slot, pass 1 then pass 2.
    pub visible_list: forge_gpu::BufferHandle,
    /// The scene's page pool and page table, which hold the clusters' vertices.
    pub pages: forge_gpu::BufferHandle,
    /// See `pages`.
    pub page_table: forge_gpu::BufferHandle,
    /// With movers (#79): what this frame wrote of them, which the passes after the draw
    /// declare.
    pub movers: Option<MoversFrame>,
    /// With the shadow rings on and no denoiser asked for them (D-108): the sun's shadow they
    /// give, as the denoiser's would be ([`Ambient::sun_shadow`]).
    pub sun_rings: Option<ImageHandle>,
    /// With the shadow rings on: what [`MeshletRenderer::trace_sun_shadow`] reads in the rays'
    /// place.
    pub rings: Option<RingFrame>,
}

/// A frame's movers as the passes after the draw read them (#79): the instance table this frame
/// wrote, and the movers' acceleration structure it built (none without ray queries).
#[derive(Clone, Copy, Debug)]
pub struct MoversFrame {
    /// The instance table.
    pub instances: forge_gpu::BufferHandle,
    /// The movers' acceleration structure's storage.
    pub tlas: Option<forge_gpu::BufferHandle>,
    /// The static structure's storage, in a scene whose static instances change (#323).
    pub static_tlas: Option<forge_gpu::BufferHandle>,
    /// The address of the movers' records of this frame, in the table.
    pub records: u64,
    /// The address of their records of the frame before, their ring's slot.
    pub previous: u64,
    /// How many movers.
    pub count: u32,
    /// The scene's origin: the frame the probes and the rays work in.
    pub origin: CellPos,
    /// With skinned meshes and rays (#165): the ray tracing's positions, which this frame's
    /// skin pass rewrote and the rays' hits read.
    pub ray_positions: Option<forge_gpu::BufferHandle>,
}

impl MoversFrame {
    /// Declares what a pass running `stages` reads of them: the table, and with `traces` the
    /// movers' structure and the skinned meshes' positions.
    pub fn declare<'b, 'f>(
        movers: Option<Self>,
        builder: forge_gpu::PassBuilder<'b, 'f>,
        stages: vk::PipelineStageFlags2,
        traces: bool,
    ) -> forge_gpu::PassBuilder<'b, 'f> {
        let Some(m) = movers else {
            return builder;
        };
        builder
            .buffer(m.instances, BufferAccess::ShaderRead(stages))
            .buffer_if(
                m.tlas.filter(|_| traces),
                BufferAccess::AccelerationStructureRead(stages),
            )
            .buffer_if(
                m.static_tlas.filter(|_| traces),
                BufferAccess::AccelerationStructureRead(stages),
            )
            .buffer_if(
                m.ray_positions.filter(|_| traces),
                BufferAccess::ShaderRead(stages),
            )
    }
}

/// Mirrors `Push` in `hzb.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HzbPush {
    src_image: u32,
    src_level: u32,
    dst_image: u32,
    dst_width: u32,
    dst_height: u32,
    pad: [u32; 3],
}

/// Handle of a mesh added to a [`MeshletSceneBuilder`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshId(u32);

impl MeshId {
    /// The mesh's index in the scene's mesh table.
    pub fn index(self) -> u32 {
        self.0
    }

    /// The handle of mesh `index`: the `index`th mesh added to a builder (a dynamic scene's
    /// editor names the meshes a scene was built with by it, #220), or for tests of the tables
    /// that hold handles.
    pub fn from_index(index: u32) -> Self {
        Self(index)
    }
}

/// Concatenates meshes and instances into the GPU tables.
#[derive(Default)]
pub struct MeshletSceneBuilder {
    meshlets: Vec<GpuMeshlet>,
    /// Every mesh's cluster pages, one after the other: where to read each.
    store: PageStore,
    /// Per mesh: its first page in the store.
    mesh_pages: Vec<u32>,
    /// The pages that hold roots (always resident).
    root_pages: Vec<u32>,
    meshes: Vec<GpuMesh>,
    instances: Vec<GpuInstance>,
    /// The scene's origin: instance transforms are given relative to it, and the rays and the
    /// probes work in its frame (issue #93).
    origin: CellPos,
    total_triangles: u64,
    /// Per mesh: its finest-level clusters (LOD level 0).
    mesh_finest: Vec<u32>,
    /// Per mesh: its highest material section (its instances need that many rows after theirs).
    mesh_sections: Vec<u32>,
    finest_clusters: u64,
    /// Work items if every instance were visible with every level possible (groups of 32
    /// clusters), or its roots when it has more of those: the bound of the work lists.
    work_bound: u64,
    /// Clusters over all instances.
    instance_meshlets: u64,
    /// The material table (the default row when none is set).
    materials: Vec<GpuMaterial>,
    /// The rows that change with the scene's clock (D-104), by row.
    motions: Vec<(u32, MaterialMotion)>,
    /// The rows that show pictures in turn (D-104), by row.
    slides: Vec<(u32, Slideshow)>,
    /// Its rows' textures may be remade in new slots (D-105, [`Self::set_streamed_textures`]).
    streamed_textures: bool,
    /// The textures its rows sample.
    textures: Option<TextureSet>,
    /// Build acceleration structures for shadow rays (issue #45), when the device has ray queries.
    ray_traced: bool,
    /// Meshes cut for the rays as one surface, and their triangles over all of them
    /// ([`MeshletSceneBuilder::set_ray_group`]).
    ray_groups: Vec<(Vec<u32>, u32)>,
    /// Meshes the rays take as ground whatever their size ([`MeshletSceneBuilder::set_ray_terrain`]).
    ray_terrain: Vec<u32>,
    /// The crowns' volumes ([`MeshletSceneBuilder::add_crown_volume`]): each mesh's spheres.
    crown_volumes: HashMap<u32, Vec<raytrace::CrownSphere>>,
    /// Meshes whose sun rays start by their cut even with cut-out sections ([`MeshletSceneBuilder::set_shadow_start_by_cut`]).
    ray_cut_start: Vec<u32>,
    /// Meshes the rays cut to a budget of their own ([`MeshletSceneBuilder::set_ray_budget`]).
    ray_budgets: HashMap<u32, u32>,
    /// The cut-out triangles' opacity micromaps ([`MeshletSceneBuilder::set_opacity_micromaps`]).
    opacity_micromaps: bool,
    /// The room a dynamic scene reserves ([`MeshletSceneBuilder::reserve_dynamic`], #220).
    dynamic: Option<DynamicCapacity>,
    /// The static instances change at run time ([`MeshletSceneBuilder::allow_static_edits`],
    /// #323).
    static_edits: bool,
    /// Instances [`MeshletSceneBuilder::add_instance_scaled`] took mirrored (a negative
    /// determinant) and drew unmirrored: logged when the scene is built.
    mirrored: u32,
    /// Instances [`MeshletSceneBuilder::add_instance_with_material`] took with a scale per axis
    /// and drew at the x axis's for all three: logged when the scene is built (#380).
    squashed: u32,
    /// The first of the pages small meshes share (#387, [`Self::pack_small_meshes`]): no mesh
    /// owns them, so a dynamic scene's editor never frees them.
    shared_pages: Option<u32>,
    /// What the scene keeps alive for one instance each ([`MeshletSceneBuilder::keep_for`]).
    instance_kept: Vec<(usize, Box<dyn std::any::Any + Send>)>,
    /// The view whose pages a streamed scene loads first
    /// ([`MeshletSceneBuilder::set_start_view`]).
    start_view: Option<StartView>,
    /// The first of the movers' instances, the table's last ones
    /// ([`MeshletSceneBuilder::reserve_movers`], #79).
    movers: Option<u32>,
    /// The pool of movers for promoted static instances, first and count
    /// ([`MeshletSceneBuilder::reserve_mover_pool`], #338).
    mover_pool: Option<(u32, u32)>,
    /// The skinned meshes ([`MeshletSceneBuilder::add_skinned_mesh`], #165).
    skins: Vec<SkinSource>,
    /// The decals on its static surfaces ([`MeshletSceneBuilder::set_decals`], D-074).
    decals: crate::decals::DecalSet,
    /// The street lamps lit beyond each frame's set ([`MeshletSceneBuilder::set_far_lamps`],
    /// #284).
    far_lamps: Option<crate::lamps::FarLamps>,
    /// Some mesh has a next step on a ladder ([`MeshletSceneBuilder::set_ladder`], D-075).
    ladders: bool,
    /// A dynamic scene's instances can fade ([`MeshletSceneBuilder::reserve_instance_fades`]).
    instance_fades: bool,
    /// Where the far shadows start ([`MeshletSceneBuilder::set_far_shadows`]), 0: never.
    far_shadows: f32,
    /// Whether a traced ray's back-face hit takes the probes' light
    /// ([`MeshletSceneBuilder::set_hollow_backs`]).
    hollow_backs: bool,
    /// What the scene keeps alive ([`MeshletSceneBuilder::keep`]).
    kept: Vec<Box<dyn std::any::Any + Send>>,
}

/// How many of a mesh's instances, the nearest, have their start view's needs worked out
/// cluster by cluster (`start_needs`); the others take the bound of the nearest of them.
const START_EXACT_INSTANCES: usize = 1024;

/// A table holding `data` with room for `room` entries in all: more than `data` holds for a
/// dynamic scene's (#220), as many for others.
fn table_with_room<T: Pod>(
    device: &Arc<Device>,
    data: &[T],
    room: usize,
    usage: vk::BufferUsageFlags,
    name: &str,
) -> Result<Buffer> {
    let buffer = device.create_buffer(BufferDesc {
        size: (room.max(data.len()) * std::mem::size_of::<T>()).max(4) as u64,
        usage: usage | vk::BufferUsageFlags::TRANSFER_DST,
        location: MemoryLocation::GpuOnly,
        category: MemoryCategory::Geometry,
        name,
    })?;
    device.write_buffer_staged(&buffer, 0, bytemuck::cast_slice(data))?;
    Ok(buffer)
}

/// A mesh whose clusters fill at most this much over all its pages shares a page with other
/// small meshes (#387): an authored scene's props (cans, signs, pipes) are each a fraction of a
/// page, often over two or three pages (its roots' and its finer levels').
const PACK_BYTES: usize = PAGE_SIZE / 2;

/// A small mesh's pages' used bytes one after the other, and where each of its pages starts in
/// them (#387): `clusters` are its records, on pages `first..first + count`, which `read` gives
/// whole, one after the other. `None` for a mesh that is not small: more than a few pages, or
/// more than [`PACK_BYTES`] used over them.
fn small_mesh_bytes<'a>(
    clusters: &[GpuMeshlet],
    (first, count): (u32, u32),
    uvs: bool,
    read: impl FnOnce() -> std::io::Result<std::borrow::Cow<'a, [u8]>>,
) -> Result<Option<(Vec<u8>, Vec<u32>)>> {
    // A mesh of more than a few pages is not small: its pages are not read.
    if count == 0
        || count > 8
        || clusters
            .iter()
            .any(|c| c.page < first || c.page - first >= count)
    {
        return Ok(None);
    }
    // The last payload's start in each page is under its used bytes: too many already, the
    // pages are not read (a file's are unpacked to read them, #215).
    let mut starts_at = vec![0usize; count as usize];
    for c in clusters {
        let local = (c.page - first) as usize;
        starts_at[local] = starts_at[local].max(c.payload as usize);
    }
    if starts_at.iter().sum::<usize>() > PACK_BYTES {
        return Ok(None);
    }
    let pages = read().map_err(|e| GpuError::Unsupported(format!("a small mesh's pages: {e}")))?;
    let mut used = vec![0usize; count as usize];
    for c in clusters {
        let local = (c.page - first) as usize;
        let at = local * PAGE_SIZE + c.payload as usize;
        let header = (c.section & forge_geom::page::SECTION_PACKED != 0).then(|| {
            forge_geom::page::Packed::from_header(
                &pages[at..at + forge_geom::page::PACKED_HEADER_BYTES],
            )
        });
        let bytes = forge_geom::page::payload_bytes(c.vertex_count, c.triangle_count, uvs, header);
        used[local] = used[local].max(c.payload as usize + bytes);
    }
    let used: Vec<usize> = used
        .iter()
        .map(|u| u.next_multiple_of(forge_geom::page::PAYLOAD_ALIGN))
        .collect();
    if used.iter().sum::<usize>() > PACK_BYTES {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    let mut starts = Vec::with_capacity(used.len());
    for (local, u) in used.iter().enumerate() {
        starts.push(bytes.len() as u32);
        bytes.extend_from_slice(&pages[local * PAGE_SIZE..local * PAGE_SIZE + u]);
    }
    Ok(Some((bytes, starts)))
}

impl MeshletSceneBuilder {
    /// Packs the clusters of every mesh whose pages hold at most [`PACK_BYTES`] together into
    /// shared pages after the others, always resident (#387): its pages' used bytes one after
    /// the other, its clusters rebased onto them, the other meshes' pages renumbered in order.
    /// Skinned meshes keep their own (the skin pass writes their vertices). Same geometry, same
    /// draws: only where the bytes lie changes. `FORGE_NO_PAGE_PACKING=1` leaves every mesh its
    /// pages (an A/B).
    fn pack_small_meshes(&mut self) -> Result<()> {
        if std::env::var("FORGE_NO_PAGE_PACKING").is_ok_and(|v| v != "0") || self.meshes.is_empty()
        {
            return Ok(());
        }
        let page_count = self.store.sources.len() as u32;
        let skinned: HashSet<u32> = self.skins.iter().map(|s| s.mesh).collect();
        let pages_of = |m: usize, mesh_pages: &[u32]| {
            (
                mesh_pages[m],
                mesh_pages.get(m + 1).copied().unwrap_or(page_count),
            )
        };
        // The meshes that pack: their pages' used bytes one after the other, and where each of
        // their pages starts in them.
        let mut packed: Vec<Option<(Vec<u8>, Vec<u32>)>> = vec![None; self.meshes.len()];
        for (m, record) in self.meshes.iter().enumerate() {
            let (first, end) = pages_of(m, &self.mesh_pages);
            if end <= first || skinned.contains(&(m as u32)) {
                continue;
            }
            let clusters =
                &self.meshlets[record.meshlet_offset as usize..][..record.meshlet_count as usize];
            packed[m] = small_mesh_bytes(clusters, (first, end - first), record.uvs != 0, || {
                self.store
                    .read_pages(first..end)
                    .map(std::borrow::Cow::Owned)
            })?;
        }
        let count = packed.iter().filter(|p| p.is_some()).count();
        if count == 0 {
            return Ok(());
        }
        // The kept pages in order, renumbered (their bytes where they are); then the shared
        // pages, appended to the memory (the packed meshes' old pages stay in it unread).
        let mut renumbered = vec![PAGE_NONE; page_count as usize];
        let mut sources = Vec::with_capacity(page_count as usize);
        let memory = Arc::make_mut(&mut self.store.memory);
        let mut mesh_pages = Vec::with_capacity(self.meshes.len());
        for (m, small) in packed.iter().enumerate() {
            mesh_pages.push(sources.len() as u32);
            if small.is_some() {
                continue;
            }
            let (first, end) = pages_of(m, &self.mesh_pages);
            for p in first..end {
                renumbered[p as usize] = sources.len() as u32;
                sources.push(self.store.sources[p as usize].clone());
            }
        }
        // Each packed mesh's place: its shared page and its bytes' offset there.
        let mut placed: Vec<Option<(u32, u32)>> = vec![None; self.meshes.len()];
        let mut shared: Vec<u32> = Vec::new();
        let mut cursor = PAGE_SIZE;
        for (m, small) in packed.iter().enumerate() {
            let Some((bytes, _)) = small else { continue };
            if cursor + bytes.len() > PAGE_SIZE {
                shared.push(sources.len() as u32);
                sources.push(PageSource::Memory(memory.len()));
                memory.resize(memory.len() + PAGE_SIZE, 0);
                cursor = 0;
            }
            let page = *shared.last().expect("a shared page");
            let PageSource::Memory(at) = sources[page as usize] else {
                unreachable!("the shared pages are in memory")
            };
            memory[at + cursor..at + cursor + bytes.len()].copy_from_slice(bytes);
            placed[m] = Some((page, cursor as u32));
            cursor += bytes.len();
        }
        // The clusters rebased, the roots renumbered with the shared pages added.
        for (m, record) in self.meshes.iter().enumerate() {
            let first = self.mesh_pages[m];
            let clusters = &mut self.meshlets[record.meshlet_offset as usize..]
                [..record.meshlet_count as usize];
            for c in clusters {
                match (placed[m], &packed[m]) {
                    (Some((page, offset)), Some((_, starts))) => {
                        c.payload += offset + starts[(c.page - first) as usize];
                        c.page = page;
                        if c.child_page != PAGE_NONE {
                            c.child_page = page;
                        }
                    }
                    _ => {
                        c.page = renumbered[c.page as usize];
                        if c.child_page != PAGE_NONE {
                            c.child_page = renumbered[c.child_page as usize];
                        }
                    }
                }
            }
        }
        let before = page_count;
        self.root_pages = self
            .root_pages
            .iter()
            .map(|&p| renumbered[p as usize])
            .filter(|&p| p != PAGE_NONE)
            .chain(shared.iter().copied())
            .collect();
        self.mesh_pages = mesh_pages;
        self.shared_pages = shared.first().copied();
        self.store.sources = sources;
        tracing::info!(
            meshes = count,
            pages_before = before,
            pages = self.store.sources.len(),
            shared = shared.len(),
            "small meshes' clusters packed into shared pages (#387)"
        );
        Ok(())
    }
}

/// `meshlets` (one mesh's clusters) with their pages numbered from `page_base`, the scene's
/// numbering.
fn rebased(meshlets: &[GpuMeshlet], page_base: u32) -> impl Iterator<Item = GpuMeshlet> + '_ {
    meshlets.iter().map(move |m| GpuMeshlet {
        page: m.page + page_base,
        child_page: if m.child_page == PAGE_NONE {
            PAGE_NONE
        } else {
            m.child_page + page_base
        },
        ..*m
    })
}

/// `mesh`'s record, its clusters from `meshlet_offset` in the scene's table, with its
/// finest-level clusters and its highest material section (a builder's mesh, or a dynamic
/// scene's, #220).
fn mesh_record(mesh: &MeshletMesh, meshlet_offset: u32) -> (GpuMesh, u32, u32) {
    // Per-level tables for the culls' LOD windows: clusters are stored level by level.
    let level_count = mesh.clusters_per_level.len().min(LOD_LEVELS);
    let mut level_offset = [0_u32; LOD_LEVELS + 1];
    let mut self_error_min = [f32::INFINITY; LOD_LEVELS];
    let mut parent_error_max = [0.0_f32; LOD_LEVELS];
    let mut self_reach_max = [0.0_f32; LOD_LEVELS];
    let mut parent_reach_max = [0.0_f32; LOD_LEVELS];
    for level in 0..level_count {
        level_offset[level + 1] = level_offset[level] + mesh.clusters_per_level[level];
    }
    let reach = |c: [f32; 3], r: f32| (Vec3::from(c) - Vec3::from(mesh.center)).length() + r;
    let mut roots = [0_u32; MAX_SHORTCUT_ROOTS];
    let mut root_count = 0;
    let mut root_error_max = 0.0_f32;
    let mut root_reach_max = 0.0_f32;
    for (index, m) in mesh.meshlets.iter().enumerate() {
        if m.parent_error.is_infinite() {
            if root_count < MAX_SHORTCUT_ROOTS {
                roots[root_count] = index as u32;
            }
            root_count += 1;
            root_error_max = root_error_max.max(m.self_error);
            root_reach_max = root_reach_max.max(reach(m.self_center, m.self_radius));
        }
    }
    if root_count > MAX_SHORTCUT_ROOTS {
        root_count = 0;
    }
    for m in &mesh.meshlets {
        let level = (m.lod_level as usize).min(level_count.saturating_sub(1));
        self_error_min[level] = self_error_min[level].min(m.self_error);
        parent_error_max[level] = parent_error_max[level].max(m.parent_error);
        self_reach_max[level] = self_reach_max[level].max(reach(m.self_center, m.self_radius));
        parent_reach_max[level] =
            parent_reach_max[level].max(reach(m.parent_center, m.parent_radius));
    }
    for value in self_error_min.iter_mut().skip(level_count) {
        *value = 0.0;
    }
    let record = GpuMesh {
        meshlet_offset,
        meshlet_count: mesh.meshlets.len() as u32,
        triangle_count: mesh.triangle_count as u32,
        level_count: level_count as u32,
        center: mesh.center,
        radius: mesh.radius,
        level_offset,
        skin: u32::MAX,
        uvs: u32::from(mesh.uvs),
        flags: 0,
        self_error_min,
        parent_error_max,
        self_reach_max,
        parent_reach_max,
        roots,
        root_count: root_count as u32,
        root_error_max,
        root_reach_max,
        material: MaterialTable::DEFAULT.0,
        ladder_next: u32::MAX,
        ladder_px: 0.0,
        ladder_band: 0.0,
        ladder_pad: 0,
    };
    let finest = mesh.meshlets.iter().filter(|m| m.lod_level == 0).count() as u32;
    let sections = mesh
        .meshlets
        .iter()
        .map(|m| (m.section & 0xFF).max((m.section >> 8) & 0xFF))
        .max()
        .unwrap_or(0);
    (record, finest, sections)
}

impl MeshletSceneBuilder {
    /// An empty builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a mesh; its pages are rebased into the scene's page table. Pages in memory are
    /// copied; pages left in a file ([`MeshletMesh::page_file`]) are read from it when needed.
    pub fn add_mesh(&mut self, mesh: &MeshletMesh) -> MeshId {
        let page_base = self.store.sources.len() as u32;
        let meshlet_offset = self.meshlets.len() as u32;
        let at = self.store.memory.len();
        let sources = PageSource::of_mesh(mesh, |offset| PageSource::Memory(at + offset));
        if matches!(sources.first(), Some(PageSource::Memory(_))) {
            Arc::make_mut(&mut self.store.memory).extend_from_slice(&mesh.pages);
        }
        self.store.sources.extend(sources);
        self.mesh_pages.push(page_base);
        self.root_pages
            .extend((0..mesh.root_pages).map(|p| page_base + p));
        self.meshlets.extend(rebased(&mesh.meshlets, page_base));
        let id = MeshId(self.meshes.len() as u32);
        let (record, finest, sections) = mesh_record(mesh, meshlet_offset);
        self.meshes.push(record);
        self.mesh_finest.push(finest);
        self.mesh_sections.push(sections);
        id
    }

    /// Appends a skinned mesh of `joints` joints (#165, `crate::skin`): its clusters' vertices
    /// follow the matrices [`MeshletScene::set_skins`] gives every frame. Show it with a mover
    /// ([`MeshletSceneBuilder::reserve_movers`]), one instance per skinned mesh: the movers'
    /// structure is the one rebuilt over its refitted structure every frame (or its static one,
    /// [`Self::set_skin_rays`]), and its vertices are its own.
    pub fn add_skinned_mesh(&mut self, skinned: &SkinnedMesh, joints: u32) -> MeshId {
        let meshlet_offset = self.meshlets.len() as u32;
        let id = self.add_mesh(&skinned.mesh);
        self.skins.push(SkinSource {
            mesh: id.0,
            meshlet_offset,
            meshlet_count: skinned.mesh.meshlets.len() as u32,
            joints,
            vertices: skinned.vertices.clone(),
            field: None,
            blend: crate::SkinBlend::Linear,
            morphs: skinned.morphs.clone(),
            more: skinned.more.clone(),
            rays: true,
        });
        id
    }

    /// Whether the rays follow the skinned mesh `mesh` ([`Self::add_skinned_mesh`]); they do by
    /// default. When not, its ray-traced copy keeps its vertices as cooked: a static structure,
    /// never refitted, while the skin pass moves what is drawn. For a body that barely moves (a
    /// crowd's idle loops) cooked in the pose it holds most: its shadows, reflections and bounce
    /// keep that pose, and the frame saves the refits (`skin/blas`). A body cooked in a pose it
    /// leaves (a rig's bind pose) casts that pose's shadow. The copy stands where the mover
    /// alone places it: what the joints' matrices carry (a heading, a root's offset) is lost, so
    /// the option suits a mesh whose joints move it about its mover's frame and no further. Its
    /// cut then takes a static mesh's steps (its cut-out rows split out, opacity micromaps).
    pub fn set_skin_rays(&mut self, mesh: MeshId, follow: bool) {
        if let Some(skin) = self.skins.iter_mut().find(|s| s.mesh == mesh.0) {
            skin.rays = follow;
        }
    }

    /// Sets how the skinned mesh `mesh` ([`Self::add_skinned_mesh`]) blends its vertices'
    /// joints: linearly by default, or as dual quaternions on request (#169, D-052).
    pub fn set_skin_blend(&mut self, mesh: MeshId, blend: crate::SkinBlend) {
        if let Some(skin) = self.skins.iter_mut().find(|s| s.mesh == mesh.0) {
            skin.blend = blend;
        }
    }

    /// Appends a displaced mesh (#185's deformable ground, [`SkinnedMesh::cook_displaced`]):
    /// a skinned mesh of one joint, which places it, whose vertices `field` raises by the
    /// heights [`MeshletScene::set_fields`] gives every frame, their normals following the
    /// field's slopes. Its joint's matrix comes with the others' ([`MeshletScene::set_skins`]),
    /// and it is shown with a mover as they are.
    pub fn add_displaced_mesh(&mut self, displaced: &SkinnedMesh, field: HeightField) -> MeshId {
        let id = self.add_skinned_mesh(displaced, 1);
        self.skins.last_mut().expect("the mesh just added").field = Some(field);
        id
    }

    /// Marks `mesh` as ground a ground window cuts (#197): its fragments inside the window
    /// [`MeshletScene::set_ground_window`] gives are not drawn, the window's mesh drawn there in
    /// their place. Its instances must stand in the scene's frame unturned (a terrain's tiles).
    pub fn set_windowed_ground(&mut self, mesh: MeshId) {
        self.meshes[mesh.0 as usize].flags |= MESH_WINDOWED_GROUND;
    }

    /// Marks `mesh` as a ground window's (#197): a displaced mesh standing in for the windowed
    /// ground ([`Self::set_windowed_ground`]). Its rows are shaded where it stands in the scene
    /// (a layered row looks its layers up there, not in its own frame, which its mover moves),
    /// and its shadow rays start as the terrain's do, clear of the cut the rays see of the ground
    /// it replaces.
    pub fn set_ground_window_mesh(&mut self, mesh: MeshId) {
        self.meshes[mesh.0 as usize].flags |= MESH_SCENE_SHADED;
    }

    /// Sets the material the instances of `mesh` take unless they name their own: those
    /// added after this call, and those the GPU placement writes.
    pub fn set_mesh_material(&mut self, mesh: MeshId, material: MaterialId) {
        self.meshes[mesh.0 as usize].material = material.0;
    }

    /// Sets the material table and the textures its rows sample (the default table, a
    /// single grey row, otherwise). The scene keeps the textures alive.
    pub fn set_materials(&mut self, table: &MaterialTable, textures: Option<TextureSet>) {
        self.materials = gpu_rows(table, textures.as_ref());
        self.textures = textures;
    }

    /// Sets the material rows ([`gpu_rows`]) of a table whose textures the caller keeps alive:
    /// scenes built one after another over the same textures (#220: the planet's, made again as
    /// the camera flies) share one [`TextureSet`] that outlives them.
    pub fn set_material_rows(&mut self, rows: Vec<GpuMaterial>) {
        self.materials = rows;
        self.textures = None;
    }

    /// Makes material row `row` change with the scene's clock (D-104,
    /// [`MeshletScene::set_material_clock`]): its texture coordinates scroll or step through a
    /// flipbook, and its glow blinks or flickers. A second call for the same row replaces the
    /// first. [`MeshletSceneBuilder::build`] refuses a row that isn't in the table, and moving
    /// coordinates on a row that doesn't read the mesh's UVs or is cut out
    /// ([`crate::material::motion`]).
    pub fn set_material_motion(&mut self, row: u32, motion: MaterialMotion) {
        match self.motions.iter_mut().find(|(r, _)| *r == row) {
            Some(slot) => slot.1 = motion,
            None => self.motions.push((row, motion)),
        }
    }

    /// Makes material row `row` show pictures in turn with the scene's clock (D-104,
    /// [`MeshletScene::set_material_clock`]): an advert board's slideshow. Each picture takes the
    /// row's colour and glow maps and its transform; a motion of the same row
    /// ([`Self::set_material_motion`]) applies over the picture. A second call for the same row
    /// replaces the first. [`MeshletSceneBuilder::build`] refuses a show without pictures, one of
    /// no length, and a row that doesn't read the mesh's UVs or is cut out.
    pub fn set_material_slides(&mut self, row: u32, show: Slideshow) {
        match self.slides.iter_mut().find(|(r, _)| *r == row) {
            Some(slot) => slot.1 = show,
            None => self.slides.push((row, show)),
        }
    }

    /// Lets the scene's textures be remade in new slots as they stream (D-105,
    /// [`MeshletScene::remap_texture`]): the scene keeps its table as built and a table per frame
    /// slot, as a scene with moving rows does, even without any.
    pub fn set_streamed_textures(&mut self, on: bool) {
        self.streamed_textures = on;
    }

    /// Asks for acceleration structures (issue #45): one per mesh at [`MeshletSceneBuilder::build_with`]
    /// (a cut of its DAG), the top-level one at [`MeshletScene::build_tlas`] once the instances
    /// are written. Ignored on devices without ray queries.
    pub fn set_ray_traced(&mut self, on: bool) {
        self.ray_traced = on;
    }

    /// Bakes the cut-out triangles' opacity micromaps for the rays (#333) on a static scene
    /// whose textures the builder holds, where the device has them: the rays skip the clear parts
    /// of leaf cards and take their solid ones without the query loop's alpha test, for the same
    /// picture. `FORGE_OMM` overrides it: 0 off, 1 on, more the finest subdivision level.
    pub fn set_opacity_micromaps(&mut self, on: bool) {
        self.opacity_micromaps = on;
    }

    /// Cuts `meshes` for the rays as one surface (#106: a ground in tiles): at one error, the
    /// finest whose triangles over all of them fit `budget`, as one mesh of them all would be
    /// cut. Each mesh's own budget no longer applies.
    pub fn set_ray_group(&mut self, meshes: &[MeshId], budget: u32) {
        self.ray_groups
            .push((meshes.iter().map(|m| m.0).collect(), budget));
    }

    /// Adds a crown's volume (D-114): `spheres` of leaves, which the rays of the crowns' world
    /// meet in place of a tree's leaf cards or an opaque proxy, each sphere taken as a hit at
    /// random by the chord a ray has through it ([`raytrace::CrownSphere`]). Nothing of it is
    /// drawn: a mesh without clusters, whose bottom-level structure is the spheres' boxes. Place
    /// it with [`Self::add_crown_instance`]. A scene built whole only (no edit brings one yet).
    ///
    /// # Panics
    /// With no sphere.
    pub fn add_crown_volume(&mut self, spheres: &[raytrace::CrownSphere]) -> MeshId {
        assert!(!spheres.is_empty(), "a crown volume with no sphere");
        let (low, high) = spheres.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(low, high), s| {
                let c = Vec3::from(s.centre);
                (low.min(c - s.radius), high.max(c + s.radius))
            },
        );
        let center = (low + high) * 0.5;
        let radius = spheres
            .iter()
            .map(|s| (Vec3::from(s.centre) - center).length() + s.radius)
            .fold(0.0, f32::max);
        let id = self.add_mesh(&MeshletMesh {
            meshlets: Vec::new(),
            pages: Vec::new(),
            page_count: 0,
            root_pages: 0,
            page_file: None,
            triangle_count: 0,
            dag_triangle_count: 0,
            clusters_per_level: Vec::new(),
            center: center.to_array(),
            radius,
            uvs: false,
        });
        self.crown_volumes.insert(id.0, spheres.to_vec());
        id
    }

    /// Places a crown's volume ([`Self::add_crown_volume`]) by `model`, each axis's scale kept
    /// (as [`Self::add_instance_scaled`]): in the crowns' structure of rays alone, which the far
    /// shadow rays trace after the scene's (D-114); in nothing drawn and in no world of the
    /// scene's own structure.
    pub fn add_crown_instance(&mut self, volume: MeshId, model: Mat4) {
        debug_assert!(
            self.crown_volumes.contains_key(&volume.0),
            "no crown volume"
        );
        self.add_instance_scaled(volume, model, MaterialTable::DEFAULT);
        self.last_into_crowns_world(INSTANCE_CROWN);
    }

    /// Places `mesh` by `model` (as [`Self::add_instance_scaled`]) in the crowns' structure of
    /// rays alone (D-114): a plant's wood, which the far shadow rays meet beside its crown's
    /// volume. Nothing of it is drawn, and no other ray meets it.
    pub fn add_crown_world_instance(&mut self, mesh: MeshId, model: Mat4, material: MaterialId) {
        self.add_instance_scaled(mesh, model, material);
        self.last_into_crowns_world(INSTANCE_CROWN_WORLD);
    }

    /// The instance just added: out of the picture and of every world of the scene's rays, in
    /// the crowns' structure.
    fn last_into_crowns_world(&mut self, kind: u32) {
        let record = self.instances.last_mut().expect("the instance just added");
        record.flags = (record.flags & !INSTANCE_VISIBILITY)
            | kind
            | INSTANCE_NO_RASTER
            | INSTANCE_NO_SHADOW_RAYS
            | INSTANCE_NO_FAR_SHADOW_RAYS
            | INSTANCE_NO_PROBE_RAYS
            | INSTANCE_NO_MIRROR_RAYS
            | INSTANCE_NO_ROOM_LIGHT
            | INSTANCE_NO_HEIGHTS;
    }

    /// Marks instance `instance` (in the order added), a far-shadow stand-in
    /// ([`Visibility::FAR_SHADOWS`]: a plant's opaque shadow proxy), as one whose crown is in the
    /// scene as a volume too (D-114): the far shadow rays that meet the crowns' volumes leave it
    /// out. The far shadow rings, drawn from it where no ray is traced, and the far rays that do
    /// not meet the volumes keep it.
    pub fn set_crown_standin(&mut self, instance: usize) {
        self.instances[instance].flags |= INSTANCE_CROWN_STANDIN;
    }

    /// Has the rays take `meshes` as ground (#220: a planet's finest tiles, under the kilometre
    /// across that marks ground otherwise): their shadow rays start clear of the cut the rays
    /// see, by twice its error ([`raytrace::TERRAIN_SHADOW_START`]), against acne where the
    /// drawn ground stands under it; traced whole, clear of their drawn far levels still (D-113:
    /// a village's surroundings in tiles).
    pub fn set_ray_terrain(&mut self, meshes: &[MeshId]) {
        self.ray_terrain.extend(meshes.iter().map(|m| m.0));
    }

    /// Has the sun's shadow rays from `meshes`' surfaces start as the lamps' do (#293, #326)
    /// even where they have cut-out sections: by twice the gap the traced cut may leave in
    /// front of them, from 2 cm to 15 cm. Every mesh without cut-outs starts so (but a
    /// terrain); one with them (a tree's leaf cards, whose normals are bent out from the crown)
    /// keeps 15 cm, as its cards would otherwise shadow each other inside the crown.
    pub fn set_shadow_start_by_cut(&mut self, meshes: &[MeshId]) {
        self.ray_cut_start.extend(meshes.iter().map(|m| m.0));
    }

    /// Cuts `meshes` for the rays each to the finest cut of at most `budget` triangles, whatever
    /// their size (#220: a planet's tiles, cut each on its own, so that a dynamic scene's tile
    /// is cut the same whichever tiles stand beside it).
    pub fn set_ray_budget(&mut self, meshes: &[MeshId], budget: u32) {
        self.ray_budgets
            .extend(meshes.iter().map(|m| (m.0, budget)));
    }

    /// Lets the scene's static instances change at run time (#323,
    /// [`MeshletScene::set_static_transform`], [`MeshletScene::set_static_visibility`]): it keeps
    /// their records on the CPU, and its static acceleration structure is built to be updated in
    /// place (fast to trace still). Not with a dynamic scene ([`Self::reserve_dynamic`]) or
    /// instances the GPU places (`crate::placement`), whose records the CPU does not hold.
    pub fn allow_static_edits(&mut self) {
        self.static_edits = true;
    }

    /// Reserves `capacity` for a scene that takes and frees meshes and instances as it runs
    /// (#220, [`MeshletScene::editor`]): its tables are made at that size. Such a scene streams
    /// its pages ([`Residency::Streamed`]) and has no GPU-placed instances or static edits. Its
    /// movers ([`Self::reserve_movers`]) and skinned meshes are the frames' (#338): the editor's
    /// instances go after the movers' slots, which it never touches, and it neither removes the
    /// meshes the movers show nor instances a skinned mesh, which only movers show.
    pub fn reserve_dynamic(&mut self, capacity: DynamicCapacity) {
        self.dynamic = Some(capacity);
    }

    /// Lets a dynamic scene's instances dissolve in and out by the camera's distance (D-106,
    /// [`SceneEditor::set_instance_fade`]): a table of 48 bytes per instance slot, the per-instance
    /// crossings a ladder uses (D-075) and the cut-outs' raster for what is mid-fade.
    pub fn reserve_instance_fades(&mut self) {
        self.instance_fades = true;
        self.ladders = true;
    }

    /// Has the scene keep `item` alive for instance `instance` (in the order added): until the
    /// scene is dropped, or in a dynamic scene until the instance leaves it (#220: a planet's
    /// tile's normal map, [`MeshletSceneBuilder::set_instance_texture`]).
    pub fn keep_for(&mut self, instance: usize, item: impl std::any::Any + Send) {
        self.instance_kept.push((instance, Box::new(item)));
    }

    /// Has a streamed scene ([`Residency::Streamed`]) load, before its first frame, the pages
    /// the cut from `view` wants (#121, `crate::streaming`'s notes), as many as its pool
    /// holds: [`MeshletScene::load_start_view`] once its instances are written. Ignored by a
    /// resident scene.
    pub fn set_start_view(&mut self, view: StartView) {
        self.start_view = Some(view);
    }

    /// Adds an instance of `mesh` with a uniform-scale transform, in its mesh's material.
    pub fn add_instance(&mut self, mesh: MeshId, model: Mat4) {
        let material = MaterialId(self.meshes[mesh.0 as usize].material);
        self.add_instance_with_material(mesh, model, material);
    }

    /// Sets where the scene stands in the world (issue #93): every instance transform is given
    /// relative to it, each instance is stored in its own cell from there, and the
    /// acceleration structure, the probes and the dust work in its frame. The world's origin
    /// unless set.
    pub fn set_origin(&mut self, origin: CellPos) {
        self.origin = origin;
    }

    /// Adds an instance of `mesh` with a uniform-scale transform relative to the scene's
    /// origin ([`Self::set_origin`]), in `material`.
    pub fn add_instance_with_material(&mut self, mesh: MeshId, model: Mat4, material: MaterialId) {
        let (scale, rotation, translation) = model.to_scale_rotation_translation();
        // By magnitude: a mirrored matrix decomposes with one axis negative, and is no stretch.
        let s = scale.abs();
        if (s.y / s.x - 1.0).abs() > 1e-3 || (s.z / s.x - 1.0).abs() > 1e-3 {
            self.squashed += 1;
        }
        let position = self.origin.offset(translation);
        self.add_instance_at(mesh, position, rotation, scale.x, material);
    }

    /// Adds an instance of `mesh` standing at `position` in the world, turned by `rotation` and
    /// scaled by `scale`, in `material`: for an instance whose place an `f32` offset from the
    /// scene's origin can't hold (a planet's tiles, thousands of kilometres out, #220).
    pub fn add_instance_at(
        &mut self,
        mesh: MeshId,
        position: CellPos,
        rotation: Quat,
        scale: f32,
        material: MaterialId,
    ) {
        self.add_instance_stretched(mesh, position, rotation, scale, [1.0; 3], material);
    }

    /// Adds an instance of `mesh` at `model` (a rotation, a scale per axis, a translation from the
    /// scene's origin) in `material`: an authored scene's instances, often stretched along an
    /// axis (D-083's district). [`Self::add_instance_with_material`] keeps the x axis's scale for
    /// all three (#380).
    pub fn add_instance_scaled(&mut self, mesh: MeshId, model: Mat4, material: MaterialId) {
        if model.determinant() < 0.0 {
            self.mirrored += 1;
        }
        let (scale, rotation, translation) = model.to_scale_rotation_translation();
        let position = self.origin.offset(translation);
        let (largest, stretch) = split_scale(scale);
        self.add_instance_stretched(mesh, position, rotation, largest, stretch, material);
    }

    /// [`Self::add_instance_at`] with each axis's share of `scale` (`stretch`, at most 1).
    fn add_instance_stretched(
        &mut self,
        mesh: MeshId,
        position: CellPos,
        rotation: Quat,
        scale: f32,
        stretch: [f32; 3],
        material: MaterialId,
    ) {
        assert!(
            self.movers.is_none(),
            "the movers are the table's last instances"
        );
        let info = self.meshes[mesh.0 as usize];
        let position = position.normalized();
        let center =
            rotation * (Vec3::from(info.center) * scale * Vec3::from(stretch)) + position.local;
        self.total_triangles += u64::from(info.triangle_count);
        self.finest_clusters += u64::from(self.mesh_finest[mesh.0 as usize]);
        self.work_bound += u64::from(self.ladder_work_bound(&info));
        self.instance_meshlets += u64::from(info.meshlet_count);
        self.instances.push(GpuInstance {
            cell: position.cell.to_array(),
            mesh: mesh.0,
            local: position.local.to_array(),
            scale,
            rotation: rotation.to_array(),
            center: center.to_array(),
            radius: info.radius * scale,
            id: self.instances.len() as u32,
            material: material.0,
            flags: 0,
            texture: 0,
            stretch,
            channels: 0,
        });
    }

    /// Gives instance `instance` (in the order added) a texture of its own, by its sampled
    /// index: a planet's tile's normal map, which its layered rows read through the mesh's UVs
    /// (`MATERIAL_FLAG_PLANET`, #220). The caller keeps the texture alive as long as the scene
    /// ([`MeshletSceneBuilder::keep`]).
    pub fn set_instance_texture(&mut self, instance: usize, sampled: u32) {
        self.instances[instance].texture = sampled + 1;
    }

    /// Sets what sees instance `instance` (in the order added; #301): the picture, the shadow
    /// rays, the probes' rays and the mirror rays. Everything by default. A mover's
    /// ([`Self::reserve_movers`]) holds as it moves: with the probes seeing movers, the grass and
    /// the characters can be left out of their rays while a door's leaf stays in.
    pub fn set_instance_visibility(&mut self, instance: usize, visibility: Visibility) {
        let record = &mut self.instances[instance];
        record.flags = (record.flags & !INSTANCE_VISIBILITY) | visibility.flags();
    }

    /// Gives instance `instance` (in the order added) the channels of the lamps it takes, a mask
    /// met against each lamp's [`crate::lamps::Lamp::channels`] (D-102): an authored scene's objects by
    /// the zone they stand in. 0, by default: every lamp.
    pub fn set_instance_channels(&mut self, instance: usize, channels: u32) {
        self.instances[instance].channels = channels;
    }

    /// Gives instance `instance` (in the order added) the material rows from `material`: a
    /// mover's ([`Self::reserve_movers`] gives each its mesh's own) keeps it as it moves, an
    /// authored scene's turning sign or fan its own colours.
    pub fn set_instance_material(&mut self, instance: usize, material: MaterialId) {
        self.instances[instance].material = material.0;
    }

    /// Has the scene keep `item` alive until it is dropped: the textures its instances name
    /// ([`MeshletSceneBuilder::set_instance_texture`]) when several scenes in turn share them.
    pub fn keep(&mut self, item: impl std::any::Any + Send) {
        self.kept.push(Box::new(item));
    }

    /// The decals on the scene's static surfaces (D-074, [`crate::decals`]): boxes in the scene's
    /// frame, their kinds' textures already in the scene's [`TextureSet`]. None by default.
    pub fn set_decals(&mut self, decals: crate::decals::DecalSet) {
        self.decals = decals;
    }

    /// The street lamps the frames light beyond their set (#284, [`crate::lamps::FarLamps`]): of
    /// `lamps` (in the frame [`MeshletScene::set_lamps`] is given), those that are street lamps
    /// and on. Each frame lights the share of their light its set does not, unshadowed. None by
    /// default.
    pub fn set_far_lamps(&mut self, lamps: &[crate::lamps::Lamp]) {
        self.far_lamps = crate::lamps::FarLamps::new(lamps);
    }

    /// The shadow rays from points `start` metres from the camera and beyond meet the far
    /// shadows' world (D-075 step 3): the instances [`Visibility::far_shadows`] keeps (a tree's
    /// opaque proxy, [`Visibility::FAR_SHADOWS`]) in place of those [`Visibility::shadows`] keeps
    /// (its cards), the switch dithered over the next quarter of the distance. A ray through a
    /// proxy has no cut-out candidate to test. 0, the default: never.
    pub fn set_far_shadows(&mut self, start: f32) {
        self.far_shadows = start.max(0.0);
    }

    /// A world of one-sided shells: a traced ray meeting a surface's back takes the probes' light
    /// instead of black. Black reads a back as a ray that started inside a solid, which holds in
    /// a scene of closed objects; in an authored city most surfaces are open shells, and the
    /// ground beside them came out black.
    pub fn set_hollow_backs(&mut self, hollow: bool) {
        self.hollow_backs = hollow;
    }

    /// What an instance of the mesh `info` can put in the work lists: its mesh's work and, on a
    /// ladder ([`Self::set_ladder`]), the costliest two neighbours down it (both while it
    /// crosses, followed `LADDER_STEPS` crossings down, #332).
    fn ladder_work_bound(&self, info: &GpuMesh) -> u32 {
        let mut bound = info.work_bound();
        let mut here = *info;
        for _ in 0..LADDER_STEPS {
            let Some(next) = self.meshes.get(here.ladder_next as usize) else {
                break;
            };
            bound = bound.max(here.work_bound() + next.work_bound());
            here = *next;
        }
        bound
    }

    /// Puts `next` after `mesh` on its ladder (D-075, #302): an instance of `mesh` whose sphere
    /// stands under `size_px` output pixels across draws `next` in its stead, the same instance
    /// (its transform, its material rows: `next`'s sections name the same rows), and in a band
    /// of `band` of that size either side of it both, each pixel keeping one of them by the
    /// frame's noise (a dithered crossing the anti-aliasing's history averages). Each
    /// instance's size is taken up to 15 % off, by its id, so a wood crosses tree by tree.
    ///
    /// Call it before adding `mesh`'s instances: their spheres grow to hold `next`. The two
    /// meshes must agree on their texture coordinates and neither be skinned (the frame reads
    /// those from the instance's mesh). The rays keep meeting `mesh` (one shape per tree for
    /// them, D-075).
    ///
    /// `next`'s own ladder is followed (#332), up to `LADDER_STEPS` crossings: past this
    /// crossing an instance measures itself against `next`'s size and band, crossing to the mesh
    /// after it. Give the far end first (`set_ladder(stand_in, far)`, then
    /// `set_ladder(tree, stand_in)`), so each sphere holds the whole ladder below it; each
    /// step's `size_px` smaller than the one above, which `next`'s own crossing is held to
    /// ([`step_after`]). A `next` that fades ([`Self::set_fade`]) fades on its own band, beside
    /// this crossing where the two bands meet (a plant's shells into its impostor, #363).
    pub fn set_ladder(&mut self, mesh: MeshId, next: MeshId, size_px: f32, band: f32) {
        assert!(mesh != next, "a mesh is not its own next step");
        let near = self.meshes[mesh.0 as usize];
        let far = self.meshes[next.0 as usize];
        assert_eq!(
            (near.uvs, near.flags),
            (far.uvs, far.flags),
            "a ladder's meshes agree on their texture coordinates and flags"
        );
        assert!(
            near.skin == u32::MAX && far.skin == u32::MAX,
            "no skinned mesh on a ladder"
        );
        // The instance's sphere is its mesh's: grown round the next mesh's, about the same
        // centre (the culls' LOD tables are measured from it).
        let reach = (Vec3::from(far.center) - Vec3::from(near.center)).length() + far.radius;
        let record = &mut self.meshes[mesh.0 as usize];
        record.radius = record.radius.max(reach);
        record.ladder_next = next.0;
        record.ladder_px = size_px.max(1.0);
        record.ladder_band = band.clamp(0.01, 0.9);
        let into = record.ladder_px;
        let after = &mut self.meshes[next.0 as usize];
        if after.ladder_next != u32::MAX {
            after.ladder_px = step_after(after.ladder_px, into);
        }
        self.ladders = true;
    }

    /// Has `mesh` dissolve away with nothing after it (#343, a ladder to nothing): an instance
    /// whose sphere stands under `size_px` output pixels across is not drawn, and in a band of
    /// `band` of that size either side of it each pixel keeps it or not by the frame's noise, as
    /// [`Self::set_ladder`]'s crossing does, so it fades rather than pops: the furniture inside
    /// buildings seen from afar, the grass far off. The culls skip it past the band; the rays
    /// keep meeting it (its shadows stay). On a ladder's next mesh, the fade is held to the
    /// crossing into it ([`step_after`]).
    pub fn set_fade(&mut self, mesh: MeshId, size_px: f32, band: f32) {
        assert!(
            self.meshes[mesh.0 as usize].skin == u32::MAX,
            "no skinned mesh fades"
        );
        let size_px = self
            .meshes
            .iter()
            .filter(|m| m.ladder_next == mesh.0)
            .fold(size_px.max(1.0), |px, m| step_after(px, m.ladder_px));
        let record = &mut self.meshes[mesh.0 as usize];
        record.ladder_next = LADDER_VANISH;
        record.ladder_px = size_px;
        record.ladder_band = band.clamp(0.01, 0.9);
        self.ladders = true;
    }

    /// The radius of `mesh`'s culling sphere as the culls measure an instance's size from it:
    /// grown by [`Self::set_ladder`] round its next mesh. Anything that crosses with the culls
    /// (an impostor taking over where a ladder's last mesh fades) measures from it too.
    pub fn mesh_radius(&self, mesh: MeshId) -> f32 {
        self.meshes[mesh.0 as usize].radius
    }

    /// The size on screen at which `mesh`'s own crossing is half done (its ladder's or fade's).
    #[cfg(test)]
    pub(crate) fn ladder_px(&self, mesh: MeshId) -> f32 {
        self.meshes[mesh.0 as usize].ladder_px
    }

    /// Number of instances so far.
    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }

    /// Reserves instance slots for a GPU pass to fill after [`MeshletSceneBuilder::build`]
    /// (`crate::placement`): `per_mesh` says how many of them show each mesh, which the
    /// scene's counts (triangles, work bound, finest clusters) need. Returns the first slot.
    pub fn reserve_instances(&mut self, per_mesh: &[(MeshId, u32)]) -> u32 {
        assert!(
            self.movers.is_none(),
            "the movers are the table's last instances"
        );
        let first = self.instances.len() as u32;
        for &(mesh, count) in per_mesh {
            let info = self.meshes[mesh.0 as usize];
            let n = u64::from(count);
            self.total_triangles += u64::from(info.triangle_count) * n;
            self.finest_clusters += u64::from(self.mesh_finest[mesh.0 as usize]) * n;
            self.work_bound += u64::from(self.ladder_work_bound(&info)) * n;
            self.instance_meshlets += u64::from(info.meshlet_count) * n;
            // Placeholders: the GPU pass writes every one of them before the first frame.
            self.instances.extend(std::iter::repeat_n(
                GpuInstance {
                    cell: [0; 3],
                    mesh: mesh.0,
                    local: [0.0; 3],
                    scale: 1.0,
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    center: [0.0; 3],
                    radius: 0.0,
                    id: 0,
                    material: info.material,
                    flags: 0,
                    texture: 0,
                    stretch: [1.0; 3],
                    channels: 0,
                },
                count as usize,
            ));
        }
        first
    }

    /// Reserves the movers (#79): instances whose transforms the CPU writes every frame
    /// ([`MeshletScene::set_movers`]), `per_mesh` saying how many show each mesh, in that
    /// order. They are the table's last instances: nothing but more movers is added after them.
    /// They stay out of the static acceleration structure. Returns the first one's index.
    ///
    /// Each system that moves instances can reserve its own (#314): every call adds its movers
    /// after the ones before, and each system writes its own with
    /// [`MeshletScene::set_movers_at`] from the index its call returned.
    pub fn reserve_movers(&mut self, per_mesh: &[(MeshId, u32)]) -> u32 {
        assert!(
            self.mover_pool.is_none(),
            "the pool of movers is reserved after the others"
        );
        let earlier = self.movers.take();
        let first = self.reserve_instances(per_mesh);
        for (k, instance) in self.instances[first as usize..].iter_mut().enumerate() {
            instance.id = first + k as u32;
        }
        self.movers = Some(earlier.unwrap_or(first));
        first
    }

    /// Reserves a pool of `count` movers for static instances promoted while they move (#338,
    /// [`MeshletScene::promote`]): a door swinging, a piece breaking off. Each is hidden until
    /// it is handed out, then shows the instance's mesh, material and texture. Size it to what
    /// moves at once: the movers' structure is rebuilt over all of them on the frames they
    /// move. One pool a scene, reserved after the other movers: its are the table's last
    /// instances. Returns the first one's index.
    pub fn reserve_mover_pool(&mut self, count: u32) -> u32 {
        assert!(self.mover_pool.is_none(), "one pool of movers a scene");
        assert!(!self.meshes.is_empty(), "a mesh for the pool to show");
        let first = self.reserve_movers(&[(MeshId(0), count)]);
        // Any mesh may show in a slot: the counts take the largest instead of the first's.
        let n = u64::from(count);
        let largest = |of: &dyn Fn(usize) -> u64| -> u64 {
            (0..self.meshes.len()).map(of).max().unwrap_or(0) - of(0)
        };
        let triangles = largest(&|m| u64::from(self.meshes[m].triangle_count));
        let finest = largest(&|m| u64::from(self.mesh_finest[m]));
        let work = largest(&|m| u64::from(self.ladder_work_bound(&self.meshes[m])));
        let meshlets = largest(&|m| u64::from(self.meshes[m].meshlet_count));
        self.total_triangles += triangles * n;
        self.finest_clusters += finest * n;
        self.work_bound += work * n;
        self.instance_meshlets += meshlets * n;
        for instance in &mut self.instances[first as usize..] {
            instance.flags = Visibility::NONE.flags();
        }
        self.mover_pool = Some((first, count));
        first
    }

    /// Uploads everything, every page resident ([`Residency::All`]).
    pub fn build(self, device: &Arc<Device>) -> Result<MeshletScene> {
        self.build_with(device, Residency::All)
    }

    /// Uploads the tables and makes the pages resident as `residency` says: all of them,
    /// each in the slot of its own index, or the roots' pages in a pool that streams the
    /// rest.
    pub fn build_with(
        mut self,
        device: &Arc<Device>,
        residency: Residency,
    ) -> Result<MeshletScene> {
        let _task = forge_core::activity::begin(
            "scene",
            format!(
                "building the scene: {} meshes, {} instances",
                self.meshes.len(),
                self.instances.len()
            ),
        );
        if self.mirrored > 0 {
            tracing::warn!(
                mirrored = self.mirrored,
                "instances given a mirrored matrix, drawn unmirrored (add_instance_scaled)"
            );
        }
        if self.squashed > 0 {
            tracing::warn!(
                squashed = self.squashed,
                "instances given a scale per axis, drawn at the x axis's for all three \
                 (add_instance_with_material; add_instance_scaled keeps them, #380)"
            );
        }
        // Small meshes share pages (#387); a dynamic scene's editor leaves the shared ones alone.
        self.pack_small_meshes()?;
        let page_count = self.store.sources.len() as u32;
        if let Some(capacity) = self.dynamic {
            self.check_dynamic(capacity, residency)?;
            if self.static_edits {
                return Err(GpuError::Unsupported(
                    "a dynamic scene edits its instances through its editor, not as static edits"
                        .to_owned(),
                ));
            }
        }
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        // Per mesh, its vertices' and triangles' ranges in the rays' tables (first, count each).
        let mut ray_ranges: Vec<(u32, u32, u32, u32)> = Vec::new();
        // The meshes' cuts for the shadow rays, read while the page store is still here.
        let rays = if self.ray_traced && device.features().ray_query {
            let start = std::time::Instant::now();
            let clusters = |mesh: &GpuMesh| {
                let first = mesh.meshlet_offset as usize;
                &self.meshlets[first..first + mesh.meshlet_count as usize]
            };
            // A group's meshes are cut at the error of the group's budget.
            let mut grouped: HashMap<usize, (f32, u32)> = HashMap::new();
            for (members, budget) in &self.ray_groups {
                let meshes: Vec<&[GpuMeshlet]> = members
                    .iter()
                    .map(|&m| clusters(&self.meshes[m as usize]))
                    .collect();
                let error = raytrace::cut_error(&meshes, *budget);
                grouped.extend(members.iter().map(|&m| (m as usize, (error, *budget))));
            }
            // The skinned meshes the rays follow: their structures are refitted (a dynamic cut).
            let skinned: Vec<usize> = self
                .skins
                .iter()
                .filter(|s| s.rays)
                .map(|s| s.mesh as usize)
                .collect();
            // Each mesh's cut on its own (its pages read and unpacked, #215), side by side.
            let cutting = forge_core::activity::begin(
                "scene",
                format!("the rays' cuts: {} meshes", self.meshes.len()),
            );
            let mut slots: Vec<Option<Result<raytrace::Cut>>> = std::iter::repeat_with(|| None)
                .take(self.meshes.len())
                .collect();
            forge_core::pack::par_chunks_mut(&mut slots, 1, 4, |m, slot| {
                let mesh = &self.meshes[m];
                slot[0] = Some((|| {
                    // A crown's volume: its spheres, no cluster to cut.
                    if let Some(spheres) = self.crown_volumes.get(&(m as u32)) {
                        return Ok(raytrace::Cut::crown(spheres));
                    }
                    let meshlets = clusters(mesh);
                    let uvs = mesh.uvs != 0;
                    let terrain = mesh.radius > 1000.0 || self.ray_terrain.contains(&(m as u32));
                    let budget = match self.ray_budgets.get(&(m as u32)) {
                        Some(&budget) => budget,
                        None if terrain => raytrace::TERRAIN_BUDGET,
                        // Traced as drawn up to FULL_DETAIL_UP_TO, cut over it.
                        None if raytrace::full_triangles(meshlets)
                            <= raytrace::FULL_DETAIL_UP_TO =>
                        {
                            u32::MAX
                        }
                        None => raytrace::TRIANGLE_BUDGET,
                    };
                    let mut cut = match grouped.get(&m) {
                        Some(&(error, budget)) => {
                            raytrace::mesh_cut_at(meshlets, &self.store, error, budget, uvs)?
                        }
                        None => raytrace::mesh_cut(meshlets, &self.store, budget, uvs)?,
                    };
                    if terrain {
                        let named = self.ray_terrain.contains(&(m as u32));
                        cut.shadow_start = raytrace::terrain_shadow_start(cut.error, named);
                    } else if self.ray_cut_start.contains(&(m as u32)) {
                        // By the cut, as the lamps' (`shadow_bias` in meshlet.slang).
                        cut.shadow_start = -1.0;
                    }
                    cut.dynamic = skinned.contains(&m);
                    Ok(cut)
                })());
            });
            let cuts = slots
                .into_iter()
                .map(|cut| cut.expect("every mesh is cut"))
                .collect::<Result<Vec<_>>>()?;
            // The meshes the rays trace coarser than they are drawn up close (#367): a warning
            // for those cut by FULL_DETAIL_UP_TO (not the terrain, a ray group or a mesh with a
            // budget of its own, whose rays start by their cut), the whole on one line.
            let coarser: Vec<(usize, u64, u64, f32)> = cuts
                .iter()
                .zip(&self.meshes)
                .enumerate()
                .filter(|(_, (cut, _))| cut.error > 0.0)
                .map(|(m, (cut, mesh))| {
                    let full = raytrace::full_triangles(clusters(mesh));
                    (m, full, cut.indices.len() as u64 / 3, cut.error)
                })
                .collect();
            let mut over: Vec<_> = coarser
                .iter()
                .filter(|c| {
                    let mesh = &self.meshes[c.0];
                    c.1 > raytrace::FULL_DETAIL_UP_TO
                        && !self.ray_budgets.contains_key(&(c.0 as u32))
                        && !grouped.contains_key(&c.0)
                        && mesh.radius <= 1000.0
                        && !self.ray_terrain.contains(&(c.0 as u32))
                })
                .collect();
            over.sort_by_key(|c| std::cmp::Reverse(c.1));
            if !over.is_empty() {
                let largest: Vec<String> = over
                    .iter()
                    .take(5)
                    .map(|c| format!("mesh {} {} -> {} (error {:.3})", c.0, c.1, c.2, c.3))
                    .collect();
                tracing::warn!(
                    meshes = over.len(),
                    largest = %largest.join(", "),
                    "meshes over {} triangles traced at a coarser cut: split them, or give them a \
                     budget of their own (#367)",
                    raytrace::FULL_DETAIL_UP_TO
                );
            }
            tracing::info!(
                meshes = cuts.len(),
                coarser = coarser.len(),
                full_triangles = coarser.iter().map(|c| c.1).sum::<u64>(),
                traced_triangles = coarser.iter().map(|c| c.2).sum::<u64>(),
                "the meshes the rays trace coarser than drawn (#367)"
            );
            // A ground window's rays start as the terrain's (#197).
            let mut cuts = cuts;
            let terrain_start = cuts.iter().map(|c| c.shadow_start).fold(0.0, f32::max);
            for (cut, mesh) in cuts.iter_mut().zip(&self.meshes) {
                if mesh.flags & MESH_SCENE_SHADED != 0 {
                    cut.shadow_start = terrain_start;
                }
            }
            // The sections each mesh's instances draw cut out or as jelly, whose triangles the
            // rays' query loop must see (#307); the others go in an opaque geometry. A dynamic
            // scene's meshes and the skinned ones the rays follow keep one opaque geometry: their
            // instances with such rows stay non-opaque as a whole (`tlas_instances_main`).
            if self.dynamic.is_none() {
                let mut masked = vec![0_u32; cuts.len()];
                // Each cut's rows once, not once an instance: the city's million rocks each read
                // their mesh's 40,000 sections for it, 31 s of its start (the owner, 2026-12-12:
                // "the loadings seem to be too long compared to what it loads").
                let rows: Vec<u32> = cuts
                    .iter()
                    .map(|cut| cut.sections.iter().max().map_or(0, |&s| s + 1).min(32))
                    .collect();
                for inst in &self.instances {
                    let Some(&rows) = rows.get(inst.mesh as usize) else {
                        continue;
                    };
                    for s in 0..rows {
                        let row = self.materials.get((inst.material + s) as usize);
                        if row.is_some_and(GpuMaterial::ray_masked) {
                            masked[inst.mesh as usize] |= 1 << s;
                        }
                    }
                }
                for (cut, masked) in cuts.iter_mut().zip(masked) {
                    if masked != 0 && !cut.dynamic {
                        cut.split(masked);
                    }
                }
            }
            let ms = start.elapsed().as_secs_f64() * 1e3;
            let capacity = self.dynamic.map(|c| raytrace::RayCapacity {
                meshes: c.meshes,
                vertices: c.ray_vertices,
                triangles: c.ray_triangles,
            });
            // A dynamic scene's meshes' places in the rays' tables, one after the other.
            let mut at = (0, 0);
            for cut in &cuts {
                let size = (cut.positions.len() as u32, cut.indices.len() as u32 / 3);
                ray_ranges.push((at.0, size.0, at.1, size.1));
                at = (at.0 + size.0, at.1 + size.1);
            }
            drop(cutting);
            let _task = forge_core::activity::begin(
                "scene",
                format!("the rays' structures: {} meshes", cuts.len()),
            );
            // The cut-out triangles' opacity micromaps (#333, `set_opacity_micromaps`), on a static
            // scene whose textures the builder holds.
            let omm_level = match std::env::var("FORGE_OMM")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
            {
                Some(0) => None,
                Some(1) => Some(opacity::MAX_LEVEL),
                Some(level) => Some(level),
                None => self.opacity_micromaps.then_some(opacity::MAX_LEVEL),
            };
            let baked = match (omm_level, device.micromap_max_level(), &self.textures) {
                (Some(level), Some(max), Some(textures)) if self.dynamic.is_none() => {
                    let placed: Vec<(u32, u32, bool)> = self
                        .instances
                        .iter()
                        .map(|i| (i.mesh, i.material, i.flags & INSTANCE_NO_PROBE_RAYS == 0))
                        .collect();
                    Some(opacity::bake(
                        &cuts,
                        &placed,
                        &self.materials,
                        textures,
                        level.min(max),
                    ))
                }
                _ => None,
            };
            Some(SceneRays::new(device, &cuts, ms, capacity, baked.as_ref())?)
        } else {
            None
        };
        // Also the fallback path's index buffer (8-bit indices, one cluster per draw).
        let pool_usage = usage | vk::BufferUsageFlags::INDEX_BUFFER;
        let mut root_room = u32::MAX;
        let mut pinned_roots = Vec::new();
        let (pool, page_table, streamer, page_slot) = match residency {
            Residency::All => {
                let bytes = self.store.read_pages(0..page_count)?;
                // The shaders address the pool in 32-bit bytes (`payload_base`).
                if bytes.len() as u64 >= 1 << 32 {
                    return Err(GpuError::Unsupported(format!(
                        "{} MiB of cluster pages exceed what the shaders address: stream them",
                        bytes.len() >> 20
                    )));
                }
                let table: Vec<u32> = (0..page_count.max(1)).collect();
                (
                    device.create_buffer_with_data(
                        &bytes,
                        pool_usage,
                        MemoryCategory::Geometry,
                        "cluster pages",
                    )?,
                    device.create_buffer_with_data(
                        &table,
                        usage,
                        MemoryCategory::Geometry,
                        "page table",
                    )?,
                    None,
                    table,
                )
            }
            Residency::Streamed(config) => {
                let pinned = std::mem::take(&mut self.root_pages);
                if config.pool_pages as usize <= pinned.len()
                    || u64::from(config.pool_pages) * PAGE_SIZE as u64 >= 1 << 32
                {
                    return Err(GpuError::Unsupported(format!(
                        "a pool of {} pages for {} root pages (and under 4 GiB)",
                        config.pool_pages,
                        pinned.len()
                    )));
                }
                let pool = device.create_buffer(BufferDesc {
                    size: u64::from(config.pool_pages) * PAGE_SIZE as u64,
                    usage: pool_usage | vk::BufferUsageFlags::TRANSFER_DST,
                    location: MemoryLocation::GpuOnly,
                    category: MemoryCategory::Geometry,
                    name: "cluster page pool",
                })?;
                device.write_buffer_staged(
                    &pool,
                    0,
                    &self.store.read_pages(pinned.iter().copied())?,
                )?;
                // A dynamic scene's numbers no page holds yet (#220).
                if let Some(capacity) = self.dynamic {
                    self.store
                        .sources
                        .resize(capacity.pages as usize, PageSource::Absent);
                }
                let mut table = vec![PAGE_NONE; self.store.sources.len().max(1)];
                for (slot, &page) in pinned.iter().enumerate() {
                    table[page as usize] = slot as u32;
                }
                let page_table = device.create_buffer_with_data(
                    &table,
                    usage,
                    MemoryCategory::Geometry,
                    "page table",
                )?;
                let store = std::mem::take(&mut self.store);
                let streamer = PageStreamer::new(device, config, store, &self.meshlets, &pinned)?;
                root_room = dynamic::root_room(config.pool_pages, pinned.len());
                pinned_roots.clone_from(&pinned);
                tracing::info!(
                    pages = page_count,
                    pool_pages = config.pool_pages,
                    root_pages = pinned.len(),
                    upload_pages = config.upload_pages,
                    "cluster pages streamed"
                );
                (pool, page_table, Some(streamer), table)
            }
        };
        // The skinned meshes (#165): their clusters' places in the pool, which their pages, roots
        // all, keep; their first clusters in the mesh records, for the motion vectors.
        let skins = if self.skins.is_empty() {
            None
        } else {
            let skins = SceneSkins::new(
                device,
                &self.skins,
                &self.meshlets,
                |page| page_slot[page as usize],
                |mesh| {
                    let follows = self.skins.iter().any(|s| s.mesh == mesh && s.rays);
                    rays.as_ref()
                        .filter(|_| follows)
                        .map(|r| r.first_vertex(mesh))
                },
            )?;
            for &(mesh, first) in &skins.meshes {
                self.meshes[mesh as usize].skin = first;
            }
            Some(skins)
        };
        let streamed = streamer.is_some();
        if self.materials.is_empty() {
            self.materials = gpu_rows(&MaterialTable::new(), None);
        }
        // A mesh's sections take the rows after its instance's: they must exist.
        if let Some(bad) = self.instances.iter().find(|i| {
            (i.material + self.mesh_sections[i.mesh as usize]) as usize >= self.materials.len()
        }) {
            return Err(GpuError::Unsupported(format!(
                "instance {} of mesh {} takes material {} and {} section rows after it, but the \n                 table has {} rows",
                bad.id,
                bad.mesh,
                bad.material,
                self.mesh_sections[bad.mesh as usize],
                self.materials.len()
            )));
        }
        let max_meshlets = self
            .meshes
            .iter()
            .map(|m| m.meshlet_count)
            .max()
            .unwrap_or(0);
        // A dynamic scene's tables are made at their capacity (#220).
        let room = |used: usize, capacity: fn(&DynamicCapacity) -> u32| {
            self.dynamic
                .as_ref()
                .map_or(used, |c| (capacity(c) as usize).max(used))
        };
        let instance_room = room(self.instances.len(), |c| c.instances);
        let cell_count = (instance_room as u64).div_ceil(64);
        let dynamic = self.dynamic.map(|capacity| {
            Box::new(dynamic::SceneDynamic::new(dynamic::DynamicSeed {
                capacity,
                root_room,
                pinned: &pinned_roots,
                fades: self.instance_fades,
                meshes: &self.meshes,
                mesh_finest: &self.mesh_finest,
                mesh_sections: &self.mesh_sections,
                mesh_pages: &self.mesh_pages,
                page_count,
                owned_pages: self.shared_pages.unwrap_or(page_count),
                ray_ranges: &ray_ranges,
                instances: &self.instances,
                kept: std::mem::take(&mut self.instance_kept),
                movers: self.movers.unwrap_or(self.instances.len() as u32)
                    ..self.instances.len() as u32,
                skinned: {
                    let mut skinned = vec![false; self.meshes.len()];
                    for s in &self.skins {
                        skinned[s.mesh as usize] = true;
                    }
                    skinned
                },
            }))
        });
        // A scene built whole keeps what its instances need as long as it lives.
        self.kept.extend(
            std::mem::take(&mut self.instance_kept)
                .into_iter()
                .map(|(_, item)| item),
        );
        // The rows the instances draw with: their own and their meshes' sections after it. A
        // table shared by several scenes holds rows a scene never shows, and the flags they
        // raise must not cost it anything: the slimes' jelly, in every scene of the city
        // demo's table, made the city's rays non-opaque and traced a jelly ray a pixel (#190).
        let mut used = vec![false; self.materials.len()];
        for i in &self.instances {
            let first = i.material as usize;
            used[first..=first + self.mesh_sections[i.mesh as usize] as usize].fill(true);
        }
        let shown =
            |f: fn(&GpuMaterial) -> bool| self.materials.iter().zip(&used).any(|(m, &u)| u && f(m));
        let (cutouts, jelly) = (shown(GpuMaterial::cut_out), shown(GpuMaterial::jelly));
        // A thin occluder drawn (D-117), or in a dynamic scene's table: the occlusion's mask.
        let thin_occluders = shown(GpuMaterial::thin)
            || (self.dynamic.is_some() && self.materials.iter().any(GpuMaterial::thin));
        // A dynamic scene's instances mostly come later (#220, a streamer's cells, #338), so any
        // cut-out row of its table may be drawn: it takes the cut-outs' raster when its table has
        // one. Counted from the instances at the start alone, a streamed district had none, took
        // no such raster, and its grilles and fences drew solid.
        let cutouts =
            cutouts || (self.dynamic.is_some() && self.materials.iter().any(GpuMaterial::cut_out));
        // A ladder's crossing takes the cut-outs' raster (D-075).
        let cutouts = cutouts || self.ladders;
        // With rows that move (D-104), the table as built is frame slot 0's, mapped, and each other
        // slot has a copy: the frame reads its slot's.
        let (materials, motions) =
            if self.motions.is_empty() && self.slides.is_empty() && !self.streamed_textures {
                let materials = device.create_buffer_with_data(
                    &self.materials,
                    usage,
                    MemoryCategory::Geometry,
                    "materials",
                )?;
                (materials, None)
            } else {
                let (materials, motions) = SceneMotions::new(
                    device,
                    &self.materials,
                    &self.motions,
                    &self.slides,
                    usage,
                    self.streamed_textures,
                )?;
                (materials, Some(motions))
            };
        // The structure's builds read the rows: an instance whose rows are all opaque tells it so
        // (#265). They read the table as built, slot 0's: a moving row is never cut out, and its
        // flags and alpha, the fields they read, never change.
        let mut rays = rays;
        if let Some(rays) = &mut rays {
            rays.set_materials(materials.address());
        }
        // The decals' tables, then the record the frame points at (D-074).
        let decals_smooth = self.decals.kinds.iter().any(|k| k.roughness.is_some());
        let decals = match self.decals.tables(|id| {
            self.textures
                .as_ref()
                .map_or(crate::material::TEXTURE_NONE, |t| t.sampled(id))
        }) {
            Some(t) => {
                let tables = device.create_buffer_with_data(
                    &t.bytes,
                    usage,
                    MemoryCategory::Geometry,
                    "decals",
                )?;
                let base = tables.address();
                let grid = crate::decals::GpuDecalGrid {
                    slots: base + t.slots,
                    indices: base + t.indices,
                    decals: base + t.decals,
                    kinds: base + t.kinds,
                    slot_mask: t.slot_mask,
                    cell: crate::decals::CELL,
                    count: t.count,
                    pad: 0,
                };
                let record = device.create_buffer_with_data(
                    bytemuck::bytes_of(&grid),
                    usage,
                    MemoryCategory::Geometry,
                    "decal grid",
                )?;
                tracing::info!(decals = t.count, "the scene's decals");
                Some((tables, record))
            }
            None => None,
        };
        // The far street lamps' grid and the record the frame points at, and a buffer a frame
        // slot of their shares of their light (#284).
        let far_lamps = self
            .far_lamps
            .take()
            .map(|far| FarLampBuffers::new(device, far))
            .transpose()?;
        Ok(MeshletScene {
            pool: GraphBuffer::new(pool),
            meshlets: Arc::new(table_with_room(
                device,
                &self.meshlets,
                room(self.meshlets.len(), |c| c.meshlets),
                usage,
                "meshlets",
            )?),
            page_table: GraphBuffer::new(page_table),
            streamer,
            page_count,
            meshes: Arc::new(table_with_room(
                device,
                &self.meshes,
                room(self.meshes.len(), |c| c.meshes),
                usage,
                "meshes",
            )?),
            dynamic,
            // Written by GPU placement (`crate::placement`) and read back once for its checksum.
            instances: GraphBuffer::new(table_with_room(
                device,
                &self.instances,
                instance_room,
                usage | vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST,
                "instances",
            )?),
            movers: self
                .movers
                .map(|first| {
                    SceneMovers::new(
                        device,
                        first,
                        &self.instances[first as usize..],
                        &self.meshes,
                        self.mover_pool,
                    )
                })
                .transpose()?,
            static_edits: self
                .static_edits
                .then(|| {
                    let count = self.movers.map_or(self.instances.len(), |m| m as usize);
                    static_edits::StaticEdits::new(device, &self.instances[..count], &self.meshes)
                })
                .transpose()?,
            indirect: (0..FRAMES_IN_FLIGHT)
                .map(|i| {
                    device
                        .create_buffer(BufferDesc {
                            size: std::mem::size_of_val(&INDIRECT_START) as u64,
                            usage: usage
                                | vk::BufferUsageFlags::INDIRECT_BUFFER
                                | vk::BufferUsageFlags::TRANSFER_DST,
                            location: MemoryLocation::GpuOnly,
                            category: MemoryCategory::Frame,
                            name: &format!("cluster cull grid {i}"),
                        })
                        .map(GraphBuffer::new)
                })
                .collect::<Result<Vec<_>>>()?,
            clusters: (0..FRAMES_IN_FLIGHT)
                .map(|i| {
                    device
                        .create_buffer(BufferDesc {
                            size: std::mem::size_of_val(&CLUSTER_ARGS_START) as u64,
                            usage: usage
                                | vk::BufferUsageFlags::INDIRECT_BUFFER
                                | vk::BufferUsageFlags::TRANSFER_DST,
                            location: MemoryLocation::GpuOnly,
                            category: MemoryCategory::Frame,
                            name: &format!("cluster draw grids {i}"),
                        })
                        .map(GraphBuffer::new)
                })
                .collect::<Result<Vec<_>>>()?,
            deferred_bytes: std::mem::size_of_val(&DEFERRED_GRID_START) as u64
                + 4 * transient_instances(instance_room as u32),
            // `CellBounds` in the shader: 32 bytes a cell (issue #93).
            cells: GraphBuffer::new(device.create_buffer(BufferDesc {
                size: 32 * cell_count.max(1),
                usage,
                location: MemoryLocation::GpuOnly,
                category: MemoryCategory::Geometry,
                name: "instance cells",
            })?),
            cells_built: false,
            cell_lists: (0..FRAMES_IN_FLIGHT)
                .map(|i| {
                    device
                        .create_buffer(BufferDesc {
                            size: 4 * (CELL_LIST_WORDS + 2 * cell_count.max(1)),
                            usage: usage
                                | vk::BufferUsageFlags::INDIRECT_BUFFER
                                | vk::BufferUsageFlags::TRANSFER_DST,
                            location: MemoryLocation::GpuOnly,
                            category: MemoryCategory::Work,
                            name: &format!("instance cell lists {i}"),
                        })
                        .map(GraphBuffer::new)
                })
                .collect::<Result<Vec<_>>>()?,
            skins,
            rays,
            materials,
            motions,
            material_count: self.materials.len() as u32,
            cutouts,
            jelly,
            thin_occluders,
            ladders: self.ladders,
            far_shadows: self.far_shadows,
            hollow_backs: self.hollow_backs,
            ground_window: Cell::new(NO_GROUND_WINDOW),
            _kept: std::mem::take(&mut self.kept),
            planet: Cell::new(GpuPlanet::default()),
            lamp_buffers: (0..FRAMES_IN_FLIGHT)
                .map(|i| {
                    device.create_buffer(BufferDesc {
                        size: NEAR_LAMPS_OFFSET + NEAR_LAMPS_BYTES,
                        usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                        location: MemoryLocation::CpuToGpu,
                        category: MemoryCategory::Frame,
                        name: &format!("lamps {i}"),
                    })
                })
                .collect::<Result<Vec<_>>>()?,
            lamp_counts: std::array::from_fn(|_| Cell::new([0; 2])),
            atlas_lamps: RefCell::new(Vec::new()),
            near_lamps: std::array::from_fn(|_| Cell::new(false)),
            decals_smooth: decals_smooth && decals.is_some(),
            decals,
            far_lamps,
            far_retired: Vec::new(),
            frame: 0,
            textures: self.textures.take(),
            texture_stream: None,
            instance_count: self.instances.len() as u32,
            origin: self.origin,
            work_bound: self.work_bound,
            instance_meshlets: self.instance_meshlets,
            max_meshlets,
            mesh_count: self.meshes.len() as u32,
            meshlet_count: self.meshlets.len() as u32,
            total_triangles: self.total_triangles,
            finest_clusters: self.finest_clusters,
            // Last: the tables move out once every field above has read them.
            start: match self.start_view {
                Some(view) if streamed => Some(Box::new(StartPrep {
                    view,
                    meshes: std::mem::take(&mut self.meshes),
                    meshlets: std::mem::take(&mut self.meshlets),
                })),
                _ => None,
            },
        })
    }
}

/// What [`MeshletScene::load_start_view`] works the start view's needs out from, kept from
/// the build (#121).
struct StartPrep {
    view: StartView,
    meshes: Vec<GpuMesh>,
    meshlets: Vec<GpuMeshlet>,
}

/// Per scene page, the pixels of error its clusters' parents would show from the start view
/// past [`streaming::START_MARGIN`] of the threshold (0 when none would): the cull's metric
/// (`lod_error_pixels` in `meshlet.slang`) in `f64`, mesh by mesh ([`mesh_start_needs`]).
fn start_needs(prep: &StartPrep, instances: &[GpuInstance], page_count: usize) -> Vec<f32> {
    let mut need = vec![0.0_f32; page_count];
    let mut of_mesh: Vec<Vec<&GpuInstance>> = vec![Vec::new(); prep.meshes.len()];
    for instance in instances {
        of_mesh[instance.mesh as usize].push(instance);
    }
    for (mesh, list) in prep.meshes.iter().zip(&of_mesh) {
        let first = mesh.meshlet_offset as usize;
        let clusters = &prep.meshlets[first..first + mesh.meshlet_count as usize];
        mesh_start_needs(&prep.view, mesh, clusters, list, |page, px| {
            need[page as usize] = need[page as usize].max(px);
        });
    }
    need
}

/// Gives `raise` (page, pixels) for each page of `mesh` (its clusters `clusters`) whose
/// clusters' parents would show past [`streaming::START_MARGIN`] of the threshold from `view`
/// on `instances`, its instances (#121; a dynamic scene's new mesh too, #220). Its
/// [`START_EXACT_INSTANCES`] nearest instances are worked out cluster by cluster; the others at
/// the bound of the nearest of them, no cluster nearer than its instance's centre less the
/// reach of its clusters' parents' spheres (`parent_reach_max`).
fn mesh_start_needs(
    view: &StartView,
    mesh: &GpuMesh,
    clusters: &[GpuMeshlet],
    instances: &[&GpuInstance],
    mut raise: impl FnMut(u32, f32),
) {
    if instances.is_empty() {
        return;
    }
    let k = f64::from(view.p11) * 0.5 * f64::from(view.viewport_height);
    let near = f64::from(view.near);
    let threshold = f64::from(view.lod_threshold_px * streaming::START_MARGIN);
    // A position relative to the camera: the cells' difference first, as the shaders do.
    let relative = |cell: [i32; 3], local: [f32; 3]| {
        (glam::IVec3::from(cell) - view.position.cell).as_dvec3() * f64::from(crate::CELL_SIZE)
            + (Vec3::from(local) - view.position.local).as_dvec3()
    };
    let reach = f64::from(
        mesh.parent_reach_max
            .iter()
            .copied()
            .filter(|r| r.is_finite())
            .fold(0.0_f32, f32::max),
    );
    // How near an instance may bring a cluster: its scale over its least distance.
    let bound = |instance: &GpuInstance| {
        let scale = f64::from(instance.scale);
        let centre = relative(instance.cell, instance.center);
        scale / (centre.length() - reach * scale).max(near)
    };
    let mut bounds: Vec<(f64, usize)> = instances
        .iter()
        .enumerate()
        .map(|(i, instance)| (bound(instance), i))
        .collect();
    let exact = bounds.len().min(START_EXACT_INSTANCES);
    if bounds.len() > exact {
        bounds.select_nth_unstable_by(exact, |a, b| b.0.total_cmp(&a.0));
    }
    let levels = (mesh.level_count as usize).max(1);
    for &(nearest, i) in &bounds[..exact] {
        let instance = instances[i];
        let rotation = DQuat::from_array(instance.rotation.map(f64::from));
        let scale = f64::from(instance.scale);
        let stretch = DVec3::from(instance.stretch.map(f64::from));
        let origin = relative(instance.cell, instance.local);
        for level in 0..levels {
            // A level whose largest parent error cannot show at the instance's least
            // distance is skipped whole: a far instance costs its coarse levels only.
            let largest = f64::from(mesh.parent_error_max[level]);
            if largest.is_finite() && largest * k * nearest <= threshold {
                continue;
            }
            let begin = mesh.level_offset[level] as usize;
            let end = if level + 1 == levels {
                clusters.len()
            } else {
                mesh.level_offset[level + 1] as usize
            };
            for c in clusters[begin..end]
                .iter()
                .filter(|c| c.parent_error.is_finite())
            {
                let centre = rotation
                    * (DVec3::from(c.parent_center.map(f64::from)) * scale * stretch)
                    + origin;
                let d = (centre.length() - f64::from(c.parent_radius) * scale).max(near);
                let px = f64::from(c.parent_error) * scale * k / d;
                if px > threshold {
                    raise(c.page, px as f32);
                }
            }
        }
    }
    // The rest: the nearest of them, `select_nth` having put it at `exact`.
    if let Some(&(nearest, _)) = bounds.get(exact) {
        for c in clusters.iter().filter(|c| c.parent_error.is_finite()) {
            let px = f64::from(c.parent_error) * k * nearest;
            if px > threshold {
                raise(c.page, px as f32);
            }
        }
    }
}

/// The uploaded scene tables.
pub struct MeshletScene {
    /// The resident cluster pages: all of them in the slot of their index, or a streamed
    /// pool (`streamer`).
    pool: GraphBuffer,
    /// The cluster records (shared with a dynamic scene's editor, which writes its new
    /// meshes' where no frame reads, #220).
    meshlets: Arc<Buffer>,
    /// Per page, its slot in `pool` (`PAGE_NONE` when absent).
    page_table: GraphBuffer,
    /// A streamed scene's residency.
    streamer: Option<PageStreamer>,
    /// The start view and the tables its needs are worked out from, until
    /// [`MeshletScene::load_start_view`] loads its pages (#121).
    start: Option<Box<StartPrep>>,
    /// Pages over all meshes (a dynamic scene's highest page number in use, plus one).
    pub page_count: u32,
    /// The mesh records (shared with a dynamic scene's editor, #220).
    meshes: Arc<Buffer>,
    /// A dynamic scene's own state (#220, [`MeshletSceneBuilder::reserve_dynamic`]).
    dynamic: Option<Box<dynamic::SceneDynamic>>,
    /// Written once (and by GPU placement), and its movers' range every frame (#79).
    instances: GraphBuffer,
    /// The movers (#79), when the scene has them.
    movers: Option<SceneMovers>,
    /// Its static instances as the CPU changes them (#323), when it allows it.
    static_edits: Option<static_edits::StaticEdits>,
    /// The skinned meshes (#165), when the scene has them.
    skins: Option<SceneSkins>,
    /// The scene's origin: the frame of the acceleration structure, the probes and the dust
    /// (issue #93).
    origin: CellPos,
    /// Per frame slot: the cluster cull's indirect grid (x, y, 1, work item count), the
    /// instance cull's ticket counter, the work items and roots it listed; then with occlusion
    /// pass 2's cluster cull grid over both segments of the lists, segment 2's work items and
    /// roots, and instance cull 2's ticket (issue #38; `INDIRECT_START`).
    indirect: Vec<GraphBuffer>,
    /// Per frame slot: per pass (pass 1 or the single pass, then pass 2) the draw grid
    /// (x, y, 1) and the count of listed clusters, then the two cluster culls' tickets.
    clusters: Vec<GraphBuffer>,
    /// Bytes of the list of the instances instance cull 1 defers to instance cull 2, behind the
    /// latter's grid (x, y, 1, count; issue #38): a transient of the frame's graph (#78).
    deferred_bytes: u64,
    /// Per cell of 64 instances (in table order), the bounding sphere of theirs: xyz centre,
    /// w radius (issue #38). Written by [`MeshletScene::build_cells`], and the movers' every
    /// frame (#79).
    cells: GraphBuffer,
    /// `cells` holds the instances as they are now.
    cells_built: bool,
    /// Per frame slot: the cell culls' grids and tickets, then the cells cell cull 1 listed
    /// and those it deferred (`CELL_LIST_START`).
    cell_lists: Vec<GraphBuffer>,
    /// Acceleration structures for shadow rays, when asked for and supported.
    rays: Option<SceneRays>,
    /// The material table ([`GpuMaterial`] rows) and the textures they sample.
    materials: Buffer,
    /// The rows that change with the scene's clock and the frame slots' own tables (D-104).
    motions: Option<SceneMotions>,
    /// Rows in `materials`.
    pub material_count: u32,
    /// Whether a row an instance draws with is cut out or double-sided: its clusters then take
    /// their own raster (#171), which a scene without any skips.
    pub cutouts: bool,
    /// Whether a row an instance draws with is jelly: the sun's shadow rays then see through it
    /// and are tinted by it (#180).
    pub jelly: bool,
    /// Whether a row an instance draws with is a thin occluder (D-117): the frames then mark its
    /// pixels for the ambient occlusion ([`MeshletRenderer::thin_mask`]), which a scene without
    /// any skips.
    pub thin_occluders: bool,
    /// Whether a mesh has a next step on a ladder (D-075, [`MeshletSceneBuilder::set_ladder`]):
    /// the frames then write each such instance's crossing.
    ladders: bool,
    /// Where the far shadows start ([`MeshletSceneBuilder::set_far_shadows`]), 0: never.
    far_shadows: f32,
    /// Whether a traced ray's back-face hit takes the probes' light
    /// ([`MeshletSceneBuilder::set_hollow_backs`]).
    hollow_backs: bool,
    /// The ground window (#197, [`Self::set_ground_window`]), as the frame block holds it.
    ground_window: Cell<[f32; 4]>,
    /// The planet ([`Self::set_planet`]), as the frame block holds it.
    planet: Cell<GpuPlanet>,
    /// Per frame slot, the lamps it lights with ([`Self::set_lamps`], D-065) and their light lists,
    /// and how many of each.
    lamp_buffers: Vec<Buffer>,
    lamp_counts: [Cell<[u32; 2]>; FRAMES_IN_FLIGHT],
    /// The frame's lamps and their stable names, for the shadow atlas (D-108).
    atlas_lamps: RefCell<Vec<crate::shadow_atlas::AtlasLampIn>>,
    /// Whether a frame slot's lamps' buffer holds the grid of lamps by columns (#386).
    near_lamps: [Cell<bool>; FRAMES_IN_FLIGHT],
    /// Its decals' tables and the record pointing into them (D-074, [`MeshletSceneBuilder::set_decals`]),
    /// none without decals.
    decals: Option<(Buffer, Buffer)>,
    /// Whether a kind of its decals lays a roughness map: only then may a decal smooth a pixel into
    /// the mirror rays' reach (#395, [`MeshletRenderer::decal_mirrors`]).
    decals_smooth: bool,
    /// The street lamps lit beyond each frame's set (#284, [`MeshletSceneBuilder::set_far_lamps`]),
    /// none without.
    far_lamps: Option<FarLampBuffers>,
    /// Far lamps' grids replaced at run time ([`MeshletScene::set_far_lamps`]), each dropped once
    /// frame `.0` begins, and the frame the scene last began.
    far_retired: Vec<(u64, FarLampBuffers)>,
    frame: u64,
    textures: Option<TextureSet>,
    /// Its textures streamed by need (D-105, [`Self::set_texture_stream`]).
    texture_stream: Option<crate::texture_stream::TextureStream>,
    /// What it keeps alive for its instances ([`MeshletSceneBuilder::keep`]).
    _kept: Vec<Box<dyn std::any::Any + Send>>,
    /// Instances.
    pub instance_count: u32,
    /// Work items if every instance were visible with every LOD level possible (groups of 32
    /// clusters), or its roots when it has more of those: the most a frame can put in either
    /// work list; a frame puts far fewer.
    pub work_bound: u64,
    instance_meshlets: u64,
    /// Largest meshlet count of any mesh.
    pub max_meshlets: u32,
    /// Distinct meshes.
    pub mesh_count: u32,
    /// Meshlets over all meshes.
    pub meshlet_count: u32,
    /// Triangles over all instances.
    pub total_triangles: u64,
    /// Finest-level clusters over all instances: the most a frame can list with LOD off (each
    /// is drawn at most once per frame; see [`MeshletRenderer::reserve_visible`]).
    pub finest_clusters: u64,
}

/// Ring slots of the movers' records: this frame's, the frame before's (which the motion vectors
/// read) and one more, so the CPU never writes a slot a frame in flight still reads.
const MOVER_SLOTS: usize = FRAMES_IN_FLIGHT + 1;

/// A scene's moving material rows (D-104) and its table's copies for the frame slots after the
/// first: frame slot 0 reads the table as built (mapped), slot `k` the `k`-th copy.
struct SceneMotions {
    /// Per moving row: its index, the row as built, its motion, its slideshow.
    rows: Vec<(u32, GpuMaterial, MaterialMotion, Option<Slideshow>)>,
    /// The table for slots 1 and after, mapped. A slot's table is written only once the frame
    /// that used it before is done.
    extra: Vec<Buffer>,
    /// The frame each slot's moving rows were last written for.
    written: Vec<Cell<Option<u64>>>,
    /// The scene's clock, seconds ([`MeshletScene::set_material_clock`]).
    clock: Cell<f64>,
    /// With streamed textures (D-105): the rows as they stand.
    all: Option<RefCell<StreamedRows>>,
}

/// A streamed-texture scene's rows (D-105): the table as built, its texture slots moved as
/// textures are remade ([`MeshletScene::remap_texture`]); per frame slot, the rows to write again
/// and the last remap its table holds.
struct StreamedRows {
    rows: Vec<GpuMaterial>,
    /// By texture slot, the rows naming it: a remap touches those alone.
    slots: HashMap<u32, Vec<u32>>,
    /// By texture slot, the moving rows (indices into [`SceneMotions::rows`]) naming it.
    moving: HashMap<u32, Vec<u32>>,
    /// The slots a slideshow shows: its pictures are written into their rows every frame, so
    /// they never move.
    shown: HashSet<u32>,
    /// Per frame slot, the rows to write again (a row twice is written twice).
    pending: Vec<Vec<u32>>,
    generation: u64,
    written: Vec<u64>,
}

impl SceneMotions {
    /// The moving rows of `table` and its tables: the one for slot 0 (returned, the scene's own)
    /// and the others' (kept).
    fn new(
        device: &Arc<Device>,
        table: &[GpuMaterial],
        motions: &[(u32, MaterialMotion)],
        slides: &[(u32, Slideshow)],
        usage: vk::BufferUsageFlags,
        streamed: bool,
    ) -> Result<(Buffer, Self)> {
        // By row: its motion (still without one) and its slideshow.
        let mut by_row: std::collections::BTreeMap<u32, (MaterialMotion, Option<Slideshow>)> =
            std::collections::BTreeMap::new();
        for &(row, motion) in motions {
            by_row.entry(row).or_default().0 = motion;
        }
        for (row, show) in slides {
            by_row.entry(*row).or_default().1 = Some(show.clone());
        }
        let mut rows = Vec::with_capacity(by_row.len());
        for (row, (motion, show)) in by_row {
            let Some(built) = table.get(row as usize) else {
                return Err(GpuError::Unsupported(format!(
                    "a material motion for row {row}, in a table of {} rows",
                    table.len()
                )));
            };
            if let Some(why) = built.refuses(&motion) {
                return Err(GpuError::Unsupported(format!(
                    "material row {row} can't move its texture coordinates: {why}"
                )));
            }
            if let Some(show) = &show {
                if show.pictures.is_empty() || show.seconds <= 0.0 {
                    return Err(GpuError::Unsupported(format!(
                        "material row {row}'s slideshow has no pictures or no length"
                    )));
                }
                if let Some(why) = built.refuses_coordinates() {
                    return Err(GpuError::Unsupported(format!(
                        "material row {row} can't show pictures in turn: {why}"
                    )));
                }
            }
            rows.push((row, *built, motion, show));
        }
        let size = std::mem::size_of_val(table) as u64;
        let mut slots = (0..FRAMES_IN_FLIGHT)
            .map(|k| {
                let buffer = device.create_buffer(BufferDesc {
                    size: size.max(4),
                    usage,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Geometry,
                    name: if k == 0 {
                        "materials"
                    } else {
                        "materials (a frame slot's, D-104)"
                    },
                })?;
                buffer.write(0, table);
                Ok(buffer)
            })
            .collect::<Result<Vec<_>>>()?;
        if !slots.iter().all(Buffer::device_local_mapped) {
            tracing::warn!(
                "the moving materials' tables are in the host's memory (no Resizable BAR): \
                 the frame's shading reads them over the bus"
            );
        }
        tracing::info!(
            rows = rows.len(),
            "material rows that move with the scene's clock (D-104)"
        );
        let first = slots.remove(0);
        let all = streamed.then(|| {
            let mut slots: HashMap<u32, Vec<u32>> = HashMap::new();
            for (k, row) in table.iter().enumerate() {
                let mut named = row.texture_slots();
                named.sort_unstable();
                named.dedup();
                for slot in named {
                    slots.entry(slot).or_default().push(k as u32);
                }
            }
            let mut moving: HashMap<u32, Vec<u32>> = HashMap::new();
            let mut shown = HashSet::new();
            for (k, (_, built, _, show)) in rows.iter().enumerate() {
                let mut named = built.texture_slots();
                named.sort_unstable();
                named.dedup();
                for slot in named {
                    moving.entry(slot).or_default().push(k as u32);
                }
                if let Some(show) = show {
                    shown.extend(show.pictures.iter().map(|p| p.picture));
                }
            }
            RefCell::new(StreamedRows {
                rows: table.to_vec(),
                slots,
                moving,
                shown,
                pending: vec![Vec::new(); FRAMES_IN_FLIGHT],
                generation: 0,
                written: vec![0; FRAMES_IN_FLIGHT],
            })
        });
        Ok((
            first,
            Self {
                rows,
                extra: slots,
                written: (0..FRAMES_IN_FLIGHT).map(|_| Cell::new(None)).collect(),
                clock: Cell::new(0.0),
                all,
            },
        ))
    }

    /// The table frame `slot` reads (`first` for slot 0, the scene's own), its moving rows written
    /// at the clock once a frame.
    fn table(&self, slot: FrameSlot, first: &Buffer) -> u64 {
        let buffer = match slot.index {
            0 => first,
            k => &self.extra[k - 1],
        };
        if self.written[slot.index].get() != Some(slot.frame_number) {
            let seconds = self.clock.get();
            let size = std::mem::size_of::<GpuMaterial>() as u64;
            // The rows a remade texture moved (D-105), before the moving rows over them.
            if let Some(all) = &self.all {
                let mut all = all.borrow_mut();
                let pending = std::mem::take(&mut all.pending[slot.index]);
                for row in pending {
                    buffer.write(u64::from(row) * size, &[all.rows[row as usize]]);
                }
                all.written[slot.index] = all.generation;
            }
            for (row, built, motion, show) in &self.rows {
                let shown = match show.as_ref().and_then(|s| s.at(seconds)) {
                    Some(slide) => built.showing(slide),
                    None => *built,
                };
                buffer.write(u64::from(*row) * size, &[shown.moved(motion, seconds)]);
            }
            self.written[slot.index].set(Some(slot.frame_number));
        }
        buffer.address()
    }
}

/// Runs of movers (first, past the last) sorted and merged where they touch or overlap (#344).
fn merge_runs(mut runs: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    runs.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(runs.len());
    for (a, b) in runs {
        match merged.last_mut() {
            Some((_, end)) if a <= *end => *end = (*end).max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

/// A mover's transform for a frame ([`MeshletScene::set_movers`], #79).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoverTransform {
    /// Its origin relative to the scene's ([`MeshletSceneBuilder::set_origin`]), metres.
    pub position: Vec3,
    /// Its rotation.
    pub rotation: Quat,
    /// Its uniform scale.
    pub scale: f32,
}

/// A scene's movers (#79): a ring of host-visible slots the CPU writes their records into every
/// frame, which `movers/upload` copies into the table's last instances.
struct SceneMovers {
    /// The first mover's instance.
    first: u32,
    /// As reserved: the mesh, the material and the id each mover keeps; a pool's slot's those
    /// of the static instance it shows (#338).
    templates: RefCell<Vec<GpuInstance>>,
    /// Per mover, its mesh's bounding sphere in object space (centre, radius).
    bounds: RefCell<Vec<Vec4>>,
    /// The pool for promoted static instances (#338), when the scene has one.
    pool: Option<RefCell<MoverPool>>,
    ring: Vec<Buffer>,
    /// The slot written last, and the one written before it (the same on the first frame).
    current: Cell<usize>,
    previous: Cell<usize>,
    /// Frames written.
    written: Cell<u64>,
    /// The records written last, to tell the frames whose movers stand as they stood (#198).
    last: RefCell<Vec<GpuInstance>>,
    /// Where movers stood and stand that moved since the shadow rings last asked (D-108).
    moved: RefCell<Vec<(DVec3, f64)>>,
    /// Frames since the records last changed. From the first on, the table, the cells and the
    /// movers' structure already hold them, and the movers have no motion of their own: their
    /// passes are skipped (#198).
    steady: Cell<u64>,
    /// The transforms the systems gave by their reservations (#314, [`MeshletScene::set_movers_at`]),
    /// and whether each stands still, until [`MeshletScene::commit_movers`] uploads them; a mover
    /// none has given yet has a scale of 0, drawn nowhere.
    staged: RefCell<Vec<(MoverTransform, bool)>>,
    /// The movers whose staged transform changed since the last commit (#344): the commit
    /// rebuilds only their records.
    dirty: RefCell<Vec<bool>>,
    /// Per ring slot, the runs of movers (first, past the last) whose records changed since the
    /// slot was last written: a slot written gets them and this frame's, nothing else (#344).
    missing: RefCell<Vec<Vec<(usize, usize)>>>,
    /// Whether this frame skipped them: its motion pass is skipped too.
    skipped: Cell<bool>,
}

/// A scene's pool of movers (#338, [`MeshletSceneBuilder::reserve_mover_pool`]): static
/// instances promoted while they move ([`MeshletScene::promote`]).
struct MoverPool {
    /// Its movers, among the scene's (from the first mover).
    slots: std::ops::Range<usize>,
    /// Its free movers' instances, the lowest last: shared with a dynamic scene's editor, which
    /// promotes on its worker.
    free: Arc<Mutex<Vec<u32>>>,
    /// Per mover of the pool, the static instance it holds, the visibility bits that instance
    /// gets back when demoted, and whether the mover shows it yet.
    held: Vec<Option<Held>>,
    /// Per mover of the pool, whether its next record is its first shown one: still, as the
    /// ring's record before it is the hidden one.
    fresh: Vec<bool>,
    /// Promotions and demotions asked for since the movers were last committed, which applies
    /// them with the static instances' edits of the same frame.
    queued: Vec<PoolChange>,
    /// Movers demoted, free again from frame `.0` on (no frame in flight reads them then).
    leaving: Vec<(u64, u32)>,
}

/// A static instance a pool's mover holds.
#[derive(Clone, Copy)]
struct Held {
    instance: u32,
    visibility: u32,
    shown: bool,
}

/// A change to a pool's mover, applied when the movers are committed.
enum PoolChange {
    Promote(u32),
    Demote(u32, MoverTransform),
}

impl SceneMovers {
    fn new(
        device: &Arc<Device>,
        first: u32,
        templates: &[GpuInstance],
        meshes: &[GpuMesh],
        pool: Option<(u32, u32)>,
    ) -> Result<Self> {
        let ring = (0..MOVER_SLOTS)
            .map(|i| {
                device.create_buffer(BufferDesc {
                    size: (templates.len().max(1) * std::mem::size_of::<GpuInstance>()) as u64,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER
                        | vk::BufferUsageFlags::TRANSFER_SRC,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("movers {i}"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            first,
            templates: RefCell::new(templates.to_vec()),
            bounds: RefCell::new(
                templates
                    .iter()
                    .map(|t| {
                        let mesh = &meshes[t.mesh as usize];
                        Vec3::from(mesh.center).extend(mesh.radius)
                    })
                    .collect(),
            ),
            pool: pool.map(|(pool_first, count)| {
                let start = (pool_first - first) as usize;
                RefCell::new(MoverPool {
                    slots: start..start + count as usize,
                    free: Arc::new(Mutex::new((pool_first..pool_first + count).rev().collect())),
                    held: vec![None; count as usize],
                    fresh: vec![false; count as usize],
                    queued: Vec::new(),
                    leaving: Vec::new(),
                })
            }),
            ring,
            current: Cell::new(0),
            previous: Cell::new(0),
            written: Cell::new(0),
            last: RefCell::new(Vec::new()),
            moved: RefCell::new(Vec::new()),
            staged: RefCell::new(vec![
                (
                    MoverTransform {
                        position: Vec3::ZERO,
                        rotation: Quat::IDENTITY,
                        scale: 0.0,
                    },
                    false,
                );
                templates.len()
            ]),
            steady: Cell::new(0),
            skipped: Cell::new(false),
            dirty: RefCell::new(vec![false; templates.len()]),
            missing: RefCell::new(vec![Vec::new(); MOVER_SLOTS]),
        })
    }

    /// How many movers there are, the pool's included.
    fn len(&self) -> usize {
        self.templates.borrow().len()
    }

    /// The pool's mover `k` (among the scene's movers), when `k` is one.
    fn pool_slot(&self, k: usize) -> Option<usize> {
        let pool = self.pool.as_ref()?.borrow();
        pool.slots.contains(&k).then(|| k - pool.slots.start)
    }

    /// A dynamic scene's promotion published (#338): the pool's mover `k` shows `template`,
    /// static instance `instance`'s, from the next commit, at `at` unless it was given a
    /// transform since it was hidden; still on its first shown frame.
    fn show(
        &self,
        k: usize,
        instance: u32,
        template: GpuInstance,
        bounds: Vec4,
        at: MoverTransform,
    ) {
        let i = self.pool_slot(k).expect("a pool's mover");
        let mut pool = self.pool.as_ref().expect("a pool").borrow_mut();
        pool.held[i] = Some(Held {
            instance,
            visibility: template.flags & INSTANCE_VISIBILITY,
            shown: true,
        });
        pool.fresh[i] = true;
        self.templates.borrow_mut()[k] = template;
        self.bounds.borrow_mut()[k] = bounds;
        let mut staged = self.staged.borrow_mut();
        if staged[k].0.scale == 0.0 {
            staged[k] = (at, true);
        }
        self.dirty.borrow_mut()[k] = true;
    }

    /// A pool's mover `k` hidden from the next commit (#338, a demotion), and free again from
    /// frame `free_from` on.
    fn hide(&self, k: usize, free_from: u64) {
        let i = self.pool_slot(k).expect("a pool's mover");
        let mut pool = self.pool.as_ref().expect("a pool").borrow_mut();
        pool.held[i] = None;
        pool.fresh[i] = false;
        pool.leaving.push((free_from, self.first + k as u32));
        self.staged.borrow_mut()[k].0.scale = 0.0;
        self.dirty.borrow_mut()[k] = true;
    }
}

impl MeshletScene {
    /// The clock of the scene's moving materials, seconds (D-104,
    /// [`MeshletSceneBuilder::set_material_motion`]): the frames drawn after it take their rows at
    /// it. Give the application's own time, such as its simulation's, so that runs which step it
    /// alike draw alike. It does nothing on a scene without moving rows.
    pub fn set_material_clock(&self, seconds: f64) {
        if let Some(motions) = &self.motions {
            motions.clock.set(seconds);
        }
    }

    /// Moves every material row's texture slot `from` to `to` (D-105: a streamed texture remade
    /// in a new slot, [`crate::material::TextureSet::remake`]). Each frame slot's table takes the
    /// rows when its slot next comes up, slot 0's too, which the rays read for every frame. Its
    /// generation for [`Self::texture_remap_done`]; `None` when no row uses `from`, the scene was
    /// built without [`MeshletSceneBuilder::set_streamed_textures`], or a slideshow shows `from`:
    /// its pictures are written into their rows every frame, so their textures stay resident
    /// (the caller keeps the old image).
    pub fn remap_texture(&mut self, from: u32, to: u32) -> Option<u64> {
        let motions = self.motions.as_mut()?;
        let all = motions.all.as_mut()?.get_mut();
        if all.shown.contains(&from) {
            return None;
        }
        if let Some(moving) = all.moving.remove(&from) {
            for &k in &moving {
                motions.rows[k as usize].1.remap_texture(from, to);
            }
            all.moving.entry(to).or_default().extend(moving);
        }
        let rows = all.slots.remove(&from).unwrap_or_default();
        if rows.is_empty() {
            return None;
        }
        for &k in &rows {
            all.rows[k as usize].remap_texture(from, to);
        }
        for pending in &mut all.pending {
            pending.extend_from_slice(&rows);
        }
        all.slots.entry(to).or_default().extend(rows);
        all.generation += 1;
        Some(all.generation)
    }

    /// Streams the scene's textures by need from now on (D-105): needs
    /// [`MeshletSceneBuilder::set_streamed_textures`], and the renderer's feedback
    /// ([`MeshletRenderer::enable_texture_feedback`]).
    pub fn set_texture_stream(
        &mut self,
        mut stream: crate::texture_stream::TextureStream,
    ) -> Result<()> {
        if let Some(set) = &self.textures {
            stream.bind(set);
        }
        stream.keep_widely_used(|slot| self.texture_rows(slot));
        stream.raise_widely_used(self)?;
        self.texture_stream = Some(stream);
        Ok(())
    }

    /// Every frame slot's table written whole from the rows as they stand, for many rows moved
    /// before the first frame ([`crate::texture_stream::TextureStream`]): nothing reads them yet.
    pub(crate) fn write_streamed_rows(&mut self) {
        let Some(motions) = self.motions.as_mut() else {
            return;
        };
        let Some(all) = motions.all.as_mut() else {
            return;
        };
        let all = all.get_mut();
        self.materials.write(0, &all.rows);
        for buffer in &motions.extra {
            buffer.write(0, &all.rows);
        }
        let generation = all.generation;
        for pending in &mut all.pending {
            pending.clear();
        }
        all.written.fill(generation);
    }

    /// How many material rows name bindless `slot` (a streamed-texture scene's; else 0).
    pub(crate) fn texture_rows(&self, slot: u32) -> usize {
        self.motions
            .as_ref()
            .and_then(|m| m.all.as_ref())
            .map_or(0, |all| all.borrow().slots.get(&slot).map_or(0, Vec::len))
    }

    /// Whether its textures stream by need ([`Self::set_texture_stream`]).
    pub fn streams_textures(&self) -> bool {
        self.texture_stream.is_some()
    }

    /// The bytes its streamed textures hold, the images remade and the bytes they uploaded.
    pub fn texture_stream_stats(&self) -> Option<(u64, u64, u64)> {
        self.texture_stream.as_ref().map(|s| s.stats())
    }

    /// Its textures, for what remakes them.
    pub(crate) fn textures_mut(&mut self) -> Option<&mut TextureSet> {
        self.textures.as_mut()
    }

    /// One frame of its texture stream, if it has one.
    fn stream_textures(&mut self, wants: Option<&[u32]>, frame: u64) -> Result<()> {
        let Some(mut stream) = self.texture_stream.take() else {
            return Ok(());
        };
        let result = stream.step(self, wants, frame);
        self.texture_stream = Some(stream);
        result
    }

    /// Whether every frame slot's table holds the remap of `generation`
    /// ([`Self::remap_texture`]): from the frame being recorded on, no frame reads the old slot,
    /// so the old image retires through `Frames::destroy_later` at it.
    pub fn texture_remap_done(&self, generation: u64) -> bool {
        self.motions
            .as_ref()
            .and_then(|m| m.all.as_ref())
            .is_some_and(|all| all.borrow().written.iter().all(|&w| w >= generation))
    }

    /// The material table frame `slot` reads: a scene with moving rows, the slot's own (D-104);
    /// else the table as built.
    fn material_table(&self, slot: FrameSlot) -> u64 {
        self.motions.as_ref().map_or_else(
            || self.materials.address(),
            |m| m.table(slot, &self.materials),
        )
    }

    /// What has changed among the casters that stay since the last call, as bounding spheres:
    /// the shadow rings' tiles under them are to be drawn again (D-108).
    fn take_ring_changes(&self) -> Vec<(DVec3, f64)> {
        let mut changes = self
            .static_edits
            .as_ref()
            .map_or(Vec::new(), |e| e.take_changed());
        if let Some(dynamic) = &self.dynamic {
            changes.append(&mut dynamic.ring_changes.borrow_mut());
        }
        changes
    }

    /// The movers' transforms for the frame about to be drawn (#79), one per reserved mover
    /// ([`MeshletSceneBuilder::reserve_movers`]) in that order: written into the next slot of
    /// their ring, which the frame copies into the instance table before its culls. Call it
    /// every frame the scene has movers, before drawing.
    pub fn set_movers(&self, transforms: &[MoverTransform]) {
        self.set_movers_still(transforms, |_| false);
    }

    /// The transforms of one system's movers for the frame about to be drawn (#314): those from
    /// instance `first` (what its [`MeshletSceneBuilder::reserve_movers`] returned) on, the ones
    /// `still` names standing still as with [`Self::set_movers_still`]. They are kept until
    /// [`Self::commit_movers`] uploads every system's at once; a mover none has given yet is
    /// drawn nowhere (a scale of 0), and one a system leaves out of a frame keeps its last.
    ///
    /// # Panics
    ///
    /// When the scene has no movers, or `first` and `transforms` reach outside them.
    pub fn set_movers_at(
        &self,
        first: u32,
        transforms: &[MoverTransform],
        still: impl Fn(usize) -> bool,
    ) {
        let movers = self.movers.as_ref().expect("a scene with movers");
        let at = first
            .checked_sub(movers.first)
            .expect("an index reserve_movers returned") as usize;
        let mut staged = movers.staged.borrow_mut();
        let mut dirty = movers.dirty.borrow_mut();
        assert!(
            at + transforms.len() <= staged.len(),
            "movers past the reserved ones"
        );
        // Only what changed is marked, for the commit to rebuild (#344).
        for (k, t) in transforms.iter().enumerate() {
            let entry = (*t, still(k));
            if staged[at + k] != entry {
                staged[at + k] = entry;
                dirty[at + k] = true;
            }
        }
    }

    /// Uploads the movers' transforms the systems gave with [`Self::set_movers_at`] (#314): once
    /// a frame, after every system has written its own, before drawing; in place of
    /// [`Self::set_movers`]. Only the movers whose transform or stillness changed are rebuilt,
    /// and the ring's slot gets them and those that changed since it was last written (#344);
    /// when none changed, the movers stand as they stood (#198).
    pub fn commit_movers(&self) {
        let Some(movers) = &self.movers else {
            return;
        };
        self.apply_pool(movers);
        let staged = movers.staged.borrow();
        let mut dirty = movers.dirty.borrow_mut();
        let mut last = movers.last.borrow_mut();
        let written = movers.written.get();
        // The runs of movers (first, past the last) to rebuild: all of them the first time.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        if written == 0 {
            last.clone_from(&movers.templates.borrow());
            runs.push((0, staged.len()));
            dirty.fill(false);
        } else {
            let mut k = 0;
            while k < dirty.len() {
                if !dirty[k] {
                    k += 1;
                    continue;
                }
                let start = k;
                while k < dirty.len() && dirty[k] {
                    dirty[k] = false;
                    k += 1;
                }
                runs.push((start, k));
            }
        }
        // Standing as they stood (a parked walker, sleeping bodies, #198): the slot written last
        // holds them, and they move no more than the camera makes them.
        if runs.is_empty() {
            movers.previous.set(movers.current.get());
            movers.steady.set(movers.steady.get() + 1);
            return;
        }
        let mut moved = movers.moved.borrow_mut();
        for &(a, b) in &runs {
            for k in a..b {
                moved.push(record_bounds(&last[k]));
                last[k] = self.mover_record(movers, k, staged[k]);
                moved.push(record_bounds(&last[k]));
            }
        }
        drop(moved);
        // The promoted movers' first shown records are written (each was marked): from the
        // next on, their motion is their own.
        if let Some(pool) = &movers.pool {
            pool.borrow_mut().fresh.fill(false);
        }
        // This slot was written MOVER_SLOTS writes ago: it also lacks what changed since.
        let slot = (written % MOVER_SLOTS as u64) as usize;
        let mut missing = movers.missing.borrow_mut();
        for (s, lacks) in missing.iter_mut().enumerate() {
            if s != slot {
                lacks.extend_from_slice(&runs);
                *lacks = merge_runs(std::mem::take(lacks));
            }
        }
        let mut write = std::mem::take(&mut missing[slot]);
        write.extend_from_slice(&runs);
        let size = std::mem::size_of::<GpuInstance>() as u64;
        for (a, b) in merge_runs(write) {
            movers.ring[slot].write(a as u64 * size, &last[a..b]);
        }
        movers.steady.set(0);
        movers.previous.set(if written == 0 {
            slot
        } else {
            movers.current.get()
        });
        movers.current.set(slot);
        movers.written.set(written + 1);
    }

    /// Mover `k`'s record at `transform`, still or not.
    fn mover_record(
        &self,
        movers: &SceneMovers,
        k: usize,
        (t, still): (MoverTransform, bool),
    ) -> GpuInstance {
        let template = movers.templates.borrow()[k];
        let bounds = movers.bounds.borrow()[k];
        // A pool's mover is hidden while it shows nothing, and still on its first shown frame
        // (#338).
        let (shown, fresh) = movers.pool_slot(k).map_or((true, false), |i| {
            let pool = movers.pool.as_ref().expect("a pool").borrow();
            (pool.held[i].is_some_and(|h| h.shown), pool.fresh[i])
        });
        let scale = if shown { t.scale } else { 0.0 };
        let position = self.origin.offset(t.position);
        let center = t.rotation * (bounds.truncate() * scale * Vec3::from(template.stretch))
            + position.local;
        GpuInstance {
            cell: position.cell.to_array(),
            local: position.local.to_array(),
            scale,
            rotation: t.rotation.to_array(),
            center: center.to_array(),
            radius: bounds.w * scale,
            // Its visibility as the builder set it (`set_instance_visibility`: a mover the probes'
            // rays pass, #299), and whether it is still this frame.
            flags: if shown {
                template.flags & INSTANCE_VISIBILITY
            } else {
                Visibility::NONE.flags()
            } | if still || fresh { INSTANCE_STILL } else { 0 },
            ..template
        }
    }

    /// [`Self::set_movers`], with the movers `still` names given no motion of their own this
    /// frame (#197): a ground window's mesh moved a step along with the heights it raises, so
    /// that its surface stands where it stood. Their pixels move as the camera makes them. A
    /// pool's movers ([`MeshletSceneBuilder::reserve_mover_pool`]) take theirs with
    /// [`Self::set_movers_at`] before it.
    pub fn set_movers_still(&self, transforms: &[MoverTransform], still: impl Fn(usize) -> bool) {
        let Some(movers) = &self.movers else {
            return;
        };
        let pool = movers.pool.as_ref().map_or(0, |p| p.borrow().slots.len());
        assert_eq!(
            transforms.len(),
            movers.len() - pool,
            "a transform per mover (the pool's aside)"
        );
        self.set_movers_at(movers.first, transforms, still);
        self.commit_movers();
    }

    /// Promotes static instance `instance` to a mover of the pool while it moves (#338, the
    /// owner's "promote while animating, demote when still"): a door about to swing. From the
    /// frame the movers are next committed ([`Self::commit_movers`]), the static record is
    /// hidden (but from the probes' rays, which keep seeing it where it stood) and the mover
    /// shows it there, on the same frame: never both, never neither. Give the mover its
    /// transforms with [`Self::set_movers_at`] from then on (its first shown frame has no motion
    /// of its own), and [`Self::demote`] it when it stands still.
    /// Returns the mover's instance, or `None` when the pool is empty: the caller then moves
    /// the static instance itself (a door snapped to its end).
    ///
    /// # Panics
    ///
    /// When the scene has no pool ([`MeshletSceneBuilder::reserve_mover_pool`]) or was built
    /// without [`MeshletSceneBuilder::allow_static_edits`] (a dynamic scene promotes through its
    /// editor), or `instance` is not a static one.
    pub fn promote(&self, instance: u32) -> Option<u32> {
        let edits = self.static_edits_of(instance);
        let movers = self.movers.as_ref().expect("a scene with a pool of movers");
        let pool = movers.pool.as_ref().expect("a scene with a pool of movers");
        let mut pool = pool.borrow_mut();
        let mover = pool.free.lock().expect("the pool").pop()?;
        let k = (mover - movers.first) as usize;
        let record = edits.record(instance);
        let start = pool.slots.start;
        pool.held[k - start] = Some(Held {
            instance,
            visibility: record.flags & INSTANCE_VISIBILITY,
            shown: false,
        });
        pool.queued.push(PoolChange::Promote(mover));
        drop(pool);
        movers.templates.borrow_mut()[k] = GpuInstance {
            flags: record.flags & INSTANCE_VISIBILITY,
            ..record
        };
        movers.bounds.borrow_mut()[k] = edits.mesh_bounds(record.mesh);
        // Where the static record stands, until the caller gives it a transform.
        let at = edits.transform(self.origin, instance);
        self.set_movers_at(mover, &[at], |_| true);
        Some(mover)
    }

    /// Demotes the pool's mover `mover` ([`Self::promote`]) once its instance stands still: from
    /// the frame the movers are next committed, the static record stands at `at` (the mover's
    /// last pose) with its visibility back, and the mover is hidden, on the same frame. The
    /// mover returns to the pool `FRAMES_IN_FLIGHT + 1` frames later.
    ///
    /// # Panics
    ///
    /// When `mover` is not a promoted mover of the pool.
    pub fn demote(&self, mover: u32, at: MoverTransform) {
        let movers = self.movers.as_ref().expect("a scene with a pool of movers");
        let k = mover.checked_sub(movers.first).expect("a pool's mover") as usize;
        let i = movers.pool_slot(k).expect("a pool's mover");
        let mut pool = movers.pool.as_ref().expect("a pool").borrow_mut();
        assert!(pool.held[i].is_some(), "a promoted mover");
        pool.queued.push(PoolChange::Demote(mover, at));
    }

    /// Whether the pool's mover `mover` shows its promoted instance yet (#338): from the frame
    /// its promotion lands (the commit after [`Self::promote`], or the frame a dynamic scene's
    /// edit is published) to the one its demotion lands.
    pub fn mover_shown(&self, mover: u32) -> bool {
        let Some(movers) = &self.movers else {
            return false;
        };
        let k = mover.wrapping_sub(movers.first) as usize;
        movers.pool_slot(k).is_some_and(|i| {
            movers.pool.as_ref().expect("a pool").borrow().held[i].is_some_and(|h| h.shown)
        })
    }

    /// Applies the pool's promotions and demotions asked for since the movers were last
    /// committed (#338), with the static instances' edits the same frame uploads; the movers
    /// demoted `FRAMES_IN_FLIGHT + 1` frames ago are free again.
    fn apply_pool(&self, movers: &SceneMovers) {
        let Some(pool) = &movers.pool else {
            return;
        };
        let frame = self.frame;
        let queued = {
            let mut pool = pool.borrow_mut();
            let MoverPool { free, leaving, .. } = &mut *pool;
            leaving.retain(|&(from, mover)| {
                if from <= frame {
                    free.lock().expect("the pool").push(mover);
                }
                from > frame
            });
            std::mem::take(&mut pool.queued)
        };
        if queued.is_empty() {
            return;
        }
        let edits = self
            .static_edits
            .as_ref()
            .expect("a scene built with allow_static_edits");
        for change in queued {
            match change {
                PoolChange::Promote(mover) => {
                    let k = (mover - movers.first) as usize;
                    let i = movers.pool_slot(k).expect("a pool's mover");
                    let mut pool = pool.borrow_mut();
                    let held = pool.held[i]
                        .as_mut()
                        .expect("a promoted mover holds its instance");
                    held.shown = true;
                    edits.set_visibility_flags(held.instance, promoted_visibility(held.visibility));
                    pool.fresh[i] = true;
                    movers.dirty.borrow_mut()[k] = true;
                }
                PoolChange::Demote(mover, at) => {
                    let k = (mover - movers.first) as usize;
                    let i = movers.pool_slot(k).expect("a pool's mover");
                    let held = pool.borrow().held[i].expect("a promoted mover");
                    edits.set_transform(self.origin, held.instance, at);
                    edits.set_visibility_flags(held.instance, held.visibility);
                    movers.hide(k, frame + FRAMES_IN_FLIGHT as u64 + 1);
                }
            }
        }
    }

    /// The skinned meshes' joints' matrices for the frame about to be drawn (#165): every
    /// skinned mesh's in the order they were added ([`MeshletSceneBuilder::add_skinned_mesh`]),
    /// each taking a vertex from its bind pose into its mover's frame, before drawing; until the
    /// first call they keep their bind pose. The skin pass runs only on the frames that bring
    /// joints or heights (#197): call it when they change and once more the frame after, so the
    /// previous positions the motion reads catch up (every frame for a body that moves).
    pub fn set_skins(&self, matrices: &[Mat4]) {
        if let Some(skins) = &self.skins {
            skins.set(matrices);
        }
    }

    /// The ground window for the frames drawn from now on (#197): `[min x, min z, max x, max z]`
    /// in the scene's frame, where the windowed ground draws no fragment
    /// ([`MeshletSceneBuilder::set_windowed_ground`]) and the window's mesh stands in for it;
    /// `None` for none. The ground's clusters that reach into it take the cut-outs' raster.
    pub fn set_ground_window(&self, window: Option<[f32; 4]>) {
        self.ground_window.set(window.unwrap_or(NO_GROUND_WINDOW));
    }

    /// The lamps frame `slot` lights with (D-065 step 1, [`crate::lamps`]): of `lamps` (the
    /// scene's frame), those `choice` keeps seen from `camera` ([`crate::lamps::choose`]). Call it
    /// each frame before the draw; none by default. The street lamps of
    /// [`MeshletSceneBuilder::set_far_lamps`] light the rest of their light unshadowed (#284).
    /// Returns the lamps kept, in the frame's order (for [`crate::LampRestir::prepare`]).
    pub fn set_lamps(
        &self,
        slot: FrameSlot,
        lamps: &[crate::lamps::Lamp],
        camera: Vec3,
        choice: crate::lamps::LampChoice,
    ) -> Vec<crate::lamps::GpuLamp> {
        let shares = crate::lamps::choose_shares(lamps, camera, choice);
        self.set_chosen_lamps(slot, lamps, &shares, camera)
    }

    /// As [`Self::set_lamps`], with the lamps already chosen: `shares` as
    /// [`crate::lamps::choose_shares`] gives them for `lamps` (whose shares the caller also hands
    /// to the clear glass, [`crate::Glass::set_unlit`]), seen from `camera` (the scene's frame),
    /// round which the lamps' grid by columns stands (#386).
    pub fn set_chosen_lamps(
        &self,
        slot: FrameSlot,
        lamps: &[crate::lamps::Lamp],
        shares: &[(usize, f32)],
        camera: Vec3,
    ) -> Vec<crate::lamps::GpuLamp> {
        let kept: Vec<crate::lamps::GpuLamp> = shares
            .iter()
            .map(|&(i, share)| crate::lamps::gpu_lamp(&lamps[i], share))
            .collect();
        // The street lamps beyond the set: the rest of each one's light (#284).
        if let Some(far) = &self.far_lamps {
            far.shares[slot.index].write(0, &far.far.weights(lamps, shares));
        }
        *self.atlas_lamps.borrow_mut() = shares
            .iter()
            .zip(&kept)
            .map(|(&(id, _), lamp)| crate::shadow_atlas::AtlasLampIn {
                id: id as u32,
                lamp: *lamp,
            })
            .collect();
        let lists = crate::lamps::lists(&kept);
        let mut near = false;
        if !kept.is_empty() {
            let buffer = &self.lamp_buffers[slot.index];
            buffer.write(0, &kept);
            buffer.write(LAMP_LISTS_OFFSET, &lists);
            // The lamps of every region by columns round the camera (#386): the record, then the
            // columns and the lists, at their addresses in the buffer.
            if let Some(grid) = crate::lamps::NearLamps::new(&kept, camera) {
                let mut bytes = vec![0_u8; std::mem::size_of::<crate::lamps::GpuNearLamps>()];
                let columns =
                    crate::columns::place(&mut bytes, bytemuck::cast_slice(&grid.columns));
                let indices =
                    crate::columns::place(&mut bytes, bytemuck::cast_slice(&grid.indices));
                if bytes.len() as u64 > NEAR_LAMPS_BYTES {
                    static SAID: std::sync::atomic::AtomicBool =
                        std::sync::atomic::AtomicBool::new(false);
                    if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        tracing::warn!(
                            bytes = bytes.len(),
                            room = NEAR_LAMPS_BYTES,
                            "the lamps' grid by columns is past its room: every lamp weighed, ReSTIR's 16 candidates over them (#386)"
                        );
                    }
                } else {
                    let base = buffer.address() + NEAR_LAMPS_OFFSET;
                    let record = crate::lamps::GpuNearLamps {
                        columns: base + columns,
                        indices: base + indices,
                        origin: grid.origin.to_array(),
                        cell: crate::lamps::NEAR_CELL,
                        side: crate::lamps::NEAR_SIDE,
                        count: grid.count,
                        regions: u32::from(grid.regions),
                        pad: [0; 2],
                    };
                    bytes[..std::mem::size_of::<crate::lamps::GpuNearLamps>()]
                        .copy_from_slice(bytemuck::bytes_of(&record));
                    buffer.write(NEAR_LAMPS_OFFSET, &bytes);
                    near = true;
                }
            }
        }
        self.lamp_counts[slot.index].set([kept.len() as u32, lists.len() as u32]);
        self.near_lamps[slot.index].set(near);
        kept
    }

    /// Makes the far street lamps' grid again from `lamps` (#284's, as
    /// [`MeshletSceneBuilder::set_far_lamps`] makes it; #338: a streamed cell's street lamps come
    /// or go, [`crate::lamps::LampTable::take_streets_changed`]), from the next frame; call it
    /// before that frame's [`Self::set_lamps`]. The grid it replaces is freed once no frame in
    /// flight reads it.
    pub fn set_far_lamps(
        &mut self,
        device: &Arc<Device>,
        lamps: &[crate::lamps::Lamp],
    ) -> Result<()> {
        let made = crate::lamps::FarLamps::new(lamps)
            .map(|far| FarLampBuffers::new(device, far))
            .transpose()?;
        if let Some(old) = std::mem::replace(&mut self.far_lamps, made) {
            self.far_retired
                .push((self.frame + FRAMES_IN_FLIGHT as u64 + 1, old));
        }
        Ok(())
    }

    /// The start of frame `frame`: the far lamps' grids no frame in flight reads any more freed.
    fn begin_scene_frame(&mut self, frame: u64) {
        self.frame = frame;
        self.far_retired.retain(|(gone, _)| *gone > frame);
    }

    /// The lamps frame `slot` lights with ([`Self::set_lamps`]).
    pub(crate) fn lamp_count(&self, slot: FrameSlot) -> u32 {
        self.lamp_counts[slot.index].get()[0]
    }

    /// Frame `slot`'s lamps as the heights' light reads them (D-122,
    /// [`crate::height_light::HeightLightView::lamps`]): after [`Self::set_lamps`].
    pub fn height_lamps(&self, slot: FrameSlot) -> crate::height_light::HeightLamps {
        let buffer = &self.lamp_buffers[slot.index];
        crate::height_light::HeightLamps {
            lamps: buffer.address(),
            count: self.lamp_counts[slot.index].get()[0],
            near: if self.near_lamps[slot.index].get() {
                buffer.address() + NEAR_LAMPS_OFFSET
            } else {
                0
            },
        }
    }

    /// The planet the frames drawn from now on stand on (#220), for the layered rows that take
    /// their layers from it ([`forge_core::material::RenderLayer::planet_layers`]). The camera's
    /// height over the sea is worked out here in `f64`, where the shaders could not.
    pub fn set_planet(&self, view: &PlanetView) {
        let height = view.camera.length() - view.radius;
        let c = view.camera.as_vec3();
        let (axis, meridian) = (view.axis, view.meridian);
        self.planet.set(GpuPlanet {
            camera: [c.x, c.y, c.z, height as f32],
            axis: [axis.x, axis.y, axis.z, view.radius as f32],
            meridian: [meridian.x, meridian.y, meridian.z, 0.0],
            map: [
                view.colour_map.unwrap_or(u32::MAX),
                u32::from(view.sea),
                u32::from(view.colour_albedo),
                view.sea_mask.unwrap_or(u32::MAX),
            ],
        });
    }

    /// Whether the frames take the cut-outs' raster (#171): with cut-out or double-sided rows,
    /// or a ground window (#197).
    fn cutout_raster(&self) -> bool {
        let w = self.ground_window.get();
        self.cutouts || w[0] <= w[2]
    }

    /// The displaced meshes' heights for the frame about to be drawn (#185): every height
    /// field's ([`MeshletSceneBuilder::add_displaced_mesh`]) in the order they were added, each
    /// row by row along x, then with [`crate::HeightField::slopes`] its slopes, x then z for each point
    /// in the same order (#197). Until the first call they are flat. The skin pass runs on the
    /// frames that bring joints or heights ([`Self::set_skins`], this): call it when they
    /// change and once more the frame after, so the previous positions the motion reads
    /// catch up.
    pub fn set_fields(&self, heights: &[f32]) {
        if let Some(skins) = &self.skins {
            skins.set_fields(heights);
        }
    }

    /// The morph targets' weights for the frame about to be drawn (#169): every morphed
    /// skinned mesh's ([`forge_geom::SkinnedMesh::cook_morphed`]) in the order they were added,
    /// each one's targets in turn. Until the first call they are 0, the targets' base. The skin
    /// pass runs on the frames that bring them, as with [`Self::set_skins`]: call it when they
    /// change and once more the frame after.
    pub fn set_morphs(&self, weights: &[f32]) {
        if let Some(skins) = &self.skins {
            skins.set_morphs(weights);
        }
    }

    /// Puts static instance `instance` (in the order added) at `transform` from the next frame
    /// drawn (#323): its record, its culling cell and its place in the static acceleration
    /// structure, which updates in place on that frame. A few hundred a frame cost a few tens of
    /// microseconds; up to 4 096 are uploaded a frame, the rest on the next ones. What swings
    /// every frame belongs to the movers (#79), which give it its own motion.
    ///
    /// # Panics
    ///
    /// When the scene was built without [`MeshletSceneBuilder::allow_static_edits`], or
    /// `instance` is not a static one.
    pub fn set_static_transform(&self, instance: u32, transform: MoverTransform) {
        let edits = self.static_edits_of(instance);
        edits.set_transform(self.origin, instance, transform);
    }

    /// Changes what sees static instance `instance` from the next frame drawn (#323): hidden
    /// (every field false), drawn again, out of the shadows, as [`Visibility`] says.
    ///
    /// # Panics
    ///
    /// As [`Self::set_static_transform`].
    pub fn set_static_visibility(&self, instance: u32, visibility: Visibility) {
        self.static_edits_of(instance)
            .set_visibility(instance, visibility);
    }

    /// Static instance `instance`'s transform as the edits leave it (#338): where a door's leaf
    /// stands before it swings, from the scene's origin.
    ///
    /// # Panics
    ///
    /// As [`Self::set_static_transform`].
    pub fn static_transform(&self, instance: u32) -> MoverTransform {
        self.static_edits_of(instance)
            .transform(self.origin, instance)
    }

    fn static_edits_of(&self, instance: u32) -> &static_edits::StaticEdits {
        let edits = self
            .static_edits
            .as_ref()
            .expect("a scene built with allow_static_edits");
        assert!(instance < edits.len(), "a static instance");
        edits
    }

    /// The instances before the movers': those the static acceleration structure holds.
    fn static_count(&self) -> u32 {
        self.movers
            .as_ref()
            .map_or(self.instance_count, |m| m.first)
    }

    /// Builds the top-level acceleration structure over the instances (issue #45), once they
    /// are written (after GPU placement). Nothing without [`MeshletSceneBuilder::set_ray_traced`]
    /// or ray queries.
    pub fn build_tlas(&mut self, device: &Arc<Device>, shaders: &ShaderCompiler) -> Result<()> {
        let _task = forge_core::activity::begin("scene", "the rays' top-level structure");
        let count = self.static_count();
        if let Some(rays) = &mut self.rays {
            let updatable = self.static_edits.is_some();
            rays.build_tlas(
                device,
                shaders,
                &self.instances,
                count,
                self.origin,
                updatable,
            )?;
            // The movers' own, rebuilt every frame (#79).
            if let Some(movers) = &self.movers {
                rays.add_movers(device, shaders, movers.len() as u32)?;
            }
        }
        Ok(())
    }

    /// Computes the bounding sphere of each cell of 64 instances (issue #38; `cell_bounds_main`
    /// in `meshlet.slang`), once the instances are written (after GPU placement). The cell cull
    /// skips a whole cell when its sphere is out of view, so the cells pay when neighbours in
    /// the table are neighbours in the world (see [`crate::placement::place`]). Initialisation
    /// only.
    pub fn build_cells(&mut self, device: &Arc<Device>, shaders: &ShaderCompiler) -> Result<()> {
        if self.instance_count == 0 {
            return Ok(());
        }
        let module = device.create_shader_module(
            &shaders.compile("meshlet.slang", "cell_bounds_main", ShaderStage::Compute)?,
            "instance cell bounds",
        )?;
        let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (module, "cell_bounds_main"),
            push_constant_bytes: std::mem::size_of::<CellBoundsPush>() as u32,
            name: "instance cell bounds",
        });
        device.destroy_shader_module(module);
        let pipeline = pipeline?;
        let push = CellBoundsPush {
            instances: self.instances.address(),
            cells: self.cells.address(),
            count: self.instance_count,
            first_cell: 0,
        };
        device.execute_compute_once(|commands| {
            commands.bind_pipeline(&pipeline);
            commands.push_constants(&pipeline, &push);
            commands.dispatch(self.instance_count.div_ceil(64), 1, 1);
        })?;
        self.cells_built = true;
        Ok(())
    }

    /// Where the scene stands ([`MeshletSceneBuilder::set_origin`]): the frame of its
    /// acceleration structure, of the probes and of the dust. A camera's position in that
    /// frame is `camera.relative_to(scene.origin())`.
    pub fn origin(&self) -> CellPos {
        self.origin
    }

    /// The acceleration structures, when the scene has them.
    pub fn rays(&self) -> Option<&SceneRays> {
        self.rays.as_ref()
    }

    /// The worlds of rays some mover is met by (`Frame::movers_rays`): the union over their
    /// templates, a pool's slot counted with the last instance it showed (more than its hidden
    /// record is met by: a walk kept, never one skipped wrongly); 0 without movers.
    fn movers_rays(&self) -> u32 {
        self.movers.as_ref().map_or(0, |movers| {
            movers
                .templates
                .borrow()
                .iter()
                .fold(0, |worlds, t| worlds | ray_worlds(t.flags))
        })
    }

    /// The first mover's instance (#79): the movers are the table's trailing range. `None`
    /// without movers.
    pub fn first_mover(&self) -> Option<u32> {
        self.movers.as_ref().map(|m| m.first)
    }

    /// The movers' instances (#79): the build's trailing range, which a dynamic scene's edits
    /// add after (#338). `None` without movers.
    pub fn movers(&self) -> Option<std::ops::Range<u32>> {
        self.movers
            .as_ref()
            .map(|m| m.first..m.first + m.len() as u32)
    }

    /// Bytes of texture the materials sample (every mip level).
    pub fn texture_bytes(&self) -> u64 {
        self.textures.as_ref().map_or(0, TextureSet::bytes)
    }

    /// Meshlets over all instances (the culling universe).
    pub fn instance_meshlets(&self) -> u64 {
        self.instance_meshlets
    }

    /// The instance table (`Instance` in `meshlet.slang`, 96 bytes each).
    pub(crate) fn instance_buffer(&self) -> &Buffer {
        &self.instances
    }

    /// The mesh table (`Mesh` in `meshlet.slang`).
    pub(crate) fn mesh_buffer(&self) -> &Buffer {
        &self.meshes
    }

    /// What the streamer did last frame, for a streamed scene ([`Residency::Streamed`]).
    pub fn streaming(&self) -> Option<StreamingStats> {
        self.streamer.as_ref().map(PageStreamer::stats)
    }

    /// Loads the pages the start view's cut wants ([`MeshletSceneBuilder::set_start_view`],
    /// #121), its needs worked out from the instances as the GPU holds them: after every pass
    /// that writes them (the GPU placement), before the first frame. Nothing for a scene
    /// without a start view, resident, or whose start view is loaded.
    pub fn load_start_view(&mut self, device: &Arc<Device>) -> Result<()> {
        let (Some(prep), Some(streamer)) = (self.start.take(), self.streamer.as_mut()) else {
            return Ok(());
        };
        let _task = forge_core::activity::begin("scene", "the first view's pages");
        let start = std::time::Instant::now();
        let size = std::mem::size_of::<GpuInstance>();
        let bytes = device.read_back(
            &self.instances,
            0,
            u64::from(self.instance_count) * size as u64,
        )?;
        let instances: Vec<GpuInstance> = bytes[..self.instance_count as usize * size]
            .chunks_exact(size)
            .map(bytemuck::pod_read_unaligned)
            .collect();
        let needs = start_needs(&prep, &instances, self.page_count as usize);
        tracing::info!(
            ms = %format_args!("{:.0}", start.elapsed().as_secs_f64() * 1e3),
            wanted = needs.iter().filter(|&&n| n > 0.0).count(),
            "the start view's cut worked out"
        );
        streamer.preload(device, &self.pool, &self.page_table, &needs)
    }
}

/// The culling camera, frozen as a unit by the freeze flag. Camera-relative (D-004, issue
/// #93): `view` and `view_proj` take positions relative to `position`, which the shaders
/// compute from the instances' cells; no world-sized number meets these matrices.
#[derive(Clone, Copy, Debug)]
pub struct CullCamera {
    /// Camera-relative → view: the camera's rotation alone (`FlyCamera::view_rotation`).
    pub view: Mat4,
    /// Camera-relative → clip.
    pub view_proj: Mat4,
    /// Where the camera stands.
    pub position: CellPos,
    /// Projection scale x.
    pub p00: f32,
    /// Projection scale y.
    pub p11: f32,
    /// Near plane distance (reversed-Z infinite projection).
    pub near: f32,
}

impl CullCamera {
    /// From the camera's rotation-only view matrix, a projection matrix and its position.
    pub fn new(view: Mat4, proj: Mat4, position: CellPos, near: f32) -> Self {
        Self {
            view,
            view_proj: proj * view,
            position,
            p00: proj.x_axis.x,
            p11: proj.y_axis.y,
            near,
        }
    }
}

/// Frustum planes (inward normals), Gribb–Hartmann; the far plane is replaced by an
/// always-pass plane because the projection is infinite.
fn frustum_planes(view_proj: Mat4) -> [[f32; 4]; 6] {
    let m = view_proj.transpose();
    let rows = [m.x_axis, m.y_axis, m.z_axis, m.w_axis];
    let plane = |p: Vec4| {
        let len = p.truncate().length().max(1e-6);
        (p / len).to_array()
    };
    [
        plane(rows[3] + rows[0]),
        plane(rows[3] - rows[0]),
        plane(rows[3] + rows[1]),
        plane(rows[3] - rows[1]),
        plane(rows[2]),
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// Per-frame counters read back two frames later.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    /// Meshlets drawn in pass 1 (previously visible) or in the single pass.
    pub meshlets_pass1: u32,
    /// Meshlets drawn in pass 2 (newly visible).
    pub meshlets_pass2: u32,
    /// Triangles emitted.
    pub triangles: u32,
    /// Meshlets rejected by the depth pyramid.
    pub occluded: u32,
    /// Instances that passed the frustum test.
    pub instances_visible: u32,
    /// Of those, the ones the previous frame's depth pyramid hid (issue #38): with instance
    /// occlusion, pass 1 skips them and instance cull 2 tests them against this frame's.
    pub instances_occluded: u32,
    /// Sum of the LOD level of every drawn meshlet (mean = sum / drawn).
    pub lod_level_sum: u32,
    /// Clusters dropped because the visible-cluster list was full: the frames in flight when
    /// the demand jumps, until [`MeshletRenderer::begin_frame`] has grown every slot's list.
    pub visible_overflow: u32,
    /// Clusters rasterised in compute (included in the pass counts).
    pub sw_clusters: u32,
    /// Their triangles (included in `triangles`).
    pub sw_triangles: u32,
    /// Work items the instance cull emitted (groups of 32 clusters of the visible instances'
    /// LOD windows).
    pub work_items: u32,
    /// Roots the instance cull listed for the instances whose roots are the whole cut (32 to
    /// a work item of the cluster culls).
    pub root_entries: u32,
    /// Work items and roots dropped because the work or root list was full (the frames in
    /// flight when the demand jumps past the lists, until [`MeshletRenderer::begin_frame`]
    /// has grown them).
    pub work_overflow: u32,
    /// Triangles of the drawn dense clusters, the software rasteriser's kind, whether it ran
    /// or not ([`SwRaster::Auto`] decides from them).
    pub dense_triangles: u32,
    /// With cells (issue #38): the cells of 64 instances cell cull 1 listed for instance cull 1.
    pub cells_listed: u32,
    /// The cells the previous pyramid hid whole (deferred to cell cull 2; their instances
    /// count as in the frustum and hidden).
    pub cells_deferred: u32,
    /// Of those, the ones this frame's pyramid did not hide (their instances go to instance
    /// cull 2).
    pub cells_opened: u32,
    /// Clusters pass 1 selected and found in view, but the previous frame's pyramid hid them:
    /// what pass 2 tests against this frame's (issue #92).
    pub rejected: u32,
}

impl FrameStats {
    /// The software rasteriser's counter line for `mode`: what it drew, and how many
    /// triangles sat in dense clusters (what [`SwRaster::Auto`] decides from).
    pub fn software_line(&self, mode: SwRaster) -> String {
        format!(
            "software raster {} (R): {:.0} k clusters, {:.2} M triangles in compute; {:.2} M triangles in dense clusters",
            mode.name(),
            f64::from(self.sw_clusters) / 1e3,
            f64::from(self.sw_triangles) / 1e6,
            f64::from(self.dense_triangles) / 1e6
        )
    }

    /// " (N hidden)", the instances in the frustum the previous pyramid hid, when they were
    /// counted (instance occlusion on, or its auto mode watching a large scene), else nothing.
    pub fn hidden_note(&self) -> String {
        if self.instances_occluded == 0 {
            String::new()
        } else {
            format!(" ({} hidden)", self.instances_occluded)
        }
    }

    /// ", cells L listed, D hidden whole (O opened again)" when the instances were culled by
    /// cells (issue #38), else nothing.
    pub fn cells_note(&self) -> String {
        if self.cells_listed + self.cells_deferred == 0 {
            String::new()
        } else {
            format!(
                ", cells {} listed, {} hidden whole ({} opened again)",
                self.cells_listed, self.cells_deferred, self.cells_opened
            )
        }
    }

    /// ", N k dropped (visible list full)" when clusters were dropped, and the same for work
    /// items, else nothing: for the counter lines, so a capped frame never reads as a
    /// complete one.
    pub fn overflow_note(&self) -> String {
        let mut note = String::new();
        if self.visible_overflow != 0 {
            note += &format!(
                ", {:.0} k dropped (visible list full)",
                f64::from(self.visible_overflow) / 1e3
            );
        }
        if self.work_overflow != 0 {
            note += &format!(
                ", {:.0} k work items or roots dropped (work list full)",
                f64::from(self.work_overflow) / 1e3
            );
        }
        note
    }
}

/// The two hierarchical-Z pyramids: pass 1 reads the one the previous frame built while this
/// frame builds the other (see [`PrevCull`]).
fn create_pyramids(device: &Arc<Device>, extent: vk::Extent2D) -> Result<[GraphImage; 2]> {
    Ok([
        create_pyramid(device, extent)?,
        create_pyramid(device, extent)?,
    ])
}

/// A hierarchical-Z pyramid: power-of-two, one storage view per level, sampled in `GENERAL`.
/// Persistent (a frozen culling camera keeps using the last one built).
fn create_pyramid(device: &Arc<Device>, extent: vk::Extent2D) -> Result<GraphImage> {
    let prev_pow2 = |v: u32| 1_u32 << (31 - v.max(1).leading_zeros());
    let (w, h) = (prev_pow2(extent.width), prev_pow2(extent.height));
    let mips = 32 - w.max(h).leading_zeros();
    let hzb = GraphImage::new(
        device,
        ImageDesc {
            width: w,
            height: h,
            format: vk::Format::R32_SFLOAT,
            usage: vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: mips,
            name: "hzb",
        },
    )?;
    tracing::info!(hzb_width = w, hzb_height = h, mips, "depth pyramid created");
    Ok(hzb)
}

/// What pass 1 of the next frame tests against: the culling view that drew this frame's
/// first pass and the pyramid built from it.
#[derive(Clone, Copy, Debug)]
struct PrevCull {
    /// Camera-relative to that frame's camera.
    view: Mat4,
    /// Where that camera stood: this frame's positions are relative to another point.
    camera: CellPos,
    p00: f32,
    p11: f32,
    jitter: Vec2,
    /// Which of the two pyramids.
    pyramid: usize,
}

/// Work items per cluster-cull workgroup (`CULL_ITEMS` in the shader).
const CULL_ITEMS: u32 = 8;
/// Work-list slots each frame slot starts with; the scene's bound, when smaller, is reserved
/// up front (see [`MeshletRenderer::begin_frame`]).
const WORK_INITIAL_CAPACITY: u32 = 1 << 14;
/// The most of a scene's bound reserved up front (8 MiB of work items).
const WORK_RESERVE_MAX: u32 = 1 << 20;
/// Most slots the work list grows to (128 MiB of work items).
const WORK_MAX_CAPACITY: u32 = 1 << 24;

/// The cluster culls' work lists, appended by the instance cull, transients of the frame's
/// graph (#78): an instance's group of 32 clusters per work item, and the root list,
/// (instance, local cluster) per root of the instances whose roots are the whole cut, read 32
/// roots to a work item after the others; `capacity` of each, 8 bytes an entry. Cluster-cull
/// workgroups the most work the lists can hold needs: `capacity` work items, then the root
/// list's `capacity` roots at 32 to an item.
fn cull_groups(capacity: u32) -> u32 {
    (capacity + capacity.div_ceil(TASK_GROUP_SIZE)).div_ceil(CULL_ITEMS)
}

/// Bytes of the cluster culls' status words (a transient, #78): one per workgroup of
/// `CULL_ITEMS` items and pass, and one more run per pass for pass 1's list of what it leaves
/// to pass 2 (issue #92) and the cut-out clusters' list (#265), cleared before the instance
/// cull.
fn cull_lookback_bytes(capacity: u32) -> u64 {
    4 * u64::from(cull_groups(capacity)) * 8
}

/// Bytes of the software rasteriser's samples for `extent`: 8 per pixel
/// (`shaders/vis64.slang`).
pub fn vis64_bytes(extent: vk::Extent2D) -> u64 {
    u64::from(extent.width.max(1)) * u64::from(extent.height.max(1)) * 8
}

/// The software rasteriser's samples, `depth << 32 | id` per pixel of `extent`, row-major
/// (`shaders/vis64.slang`), created empty (zero). The merge clears what it takes, so the
/// buffer is empty again at the end of every frame.
fn create_vis64(device: &Arc<Device>, extent: vk::Extent2D) -> Result<GraphBuffer> {
    let samples = vec![0_u64; (vis64_bytes(extent) / 8) as usize];
    Ok(GraphBuffer::new(device.create_buffer_with_data(
        &samples,
        vk::BufferUsageFlags::STORAGE_BUFFER,
        MemoryCategory::Targets,
        "software raster samples",
    )?))
}

/// Declares the meshlet passes for one scene.
pub struct MeshletRenderer {
    device: Arc<Device>,
    path: GeometryPath,
    /// The grass near the camera (#300, [`Self::set_grass`]): none by default.
    grass: Option<crate::grass::Grass>,
    /// The grass's sway time now and the frame before, seconds ([`Self::set_grass_time`]).
    grass_clock: Cell<[f32; 2]>,
    /// The draw pipelines: mesh shaders, or vertex + fragment on the fallback path.
    pipeline_solid: Pipeline,
    pipeline_wire: Pipeline,
    /// The cut-out and double-sided clusters' draw (#171): no face culled, fragments tested.
    pipeline_cutouts: Pipeline,
    pipeline_hzb: Pipeline,
    pipeline_cull: Pipeline,
    /// Instance cull 2: the instances pass 1 deferred, against this frame's pyramid (issue #38).
    pipeline_cull_deferred: Pipeline,
    /// The cell culls ahead of the instance culls (issue #38): cells of 64 instances against
    /// the frustum and the previous pyramid, then the deferred cells against this frame's.
    pipeline_cell_cull: Pipeline,
    /// The movers' cells' bounds, every frame (`cell_bounds_main`, #79).
    pipeline_cell_bounds: Pipeline,
    /// The movers' motion vectors, and their per-slot block (`GpuMoverMotion`).
    pipeline_mover_motion: Pipeline,
    /// D-117: the pixels that show a thin occluder, for the ambient occlusion.
    pipeline_thin_mask: Pipeline,
    /// The skin pass (#165).
    pipeline_skin: Pipeline,
    mover_motion_blocks: Vec<Buffer>,
    pipeline_cell_cull_deferred: Pipeline,
    pipeline_cluster_cull: Pipeline,
    /// The same for a streamed scene (the LOD cut follows the resident pages).
    pipeline_cluster_cull_streamed: Pipeline,
    /// The software rasteriser and its merge, on devices with 64-bit buffer atomics.
    pipeline_sw_raster: Option<Pipeline>,
    pipeline_merge: Option<Pipeline>,
    /// The shading passes, one per material class: the standard one over the whole target
    /// (it also lists the tiles of the others), each other over its tiles.
    pipeline_resolve: [Pipeline; MATERIAL_CLASSES],
    /// The mirror rays of the smooth rows (issue #52): devices with ray queries only.
    pipeline_reflections: Option<Pipeline>,
    /// The screen's reflections (D-108, step 3), made when first asked for.
    screen_reflections: Option<ScreenReflections>,
    /// Whether the smooth rows' reflections come from the screen (`r.reflections.mode`).
    pub reflections_on_screen: bool,
    /// The most steps a reflected ray takes over the screen (`r.reflections.screen_steps`).
    pub screen_steps: u32,
    /// How far behind a surface a reflected ray may be and meet it, metres (`r.reflections.thickness`).
    pub screen_thickness: f32,
    /// The sun's shadow rays for SIGMA (#172): devices with ray queries only.
    pipeline_sun_shadow: Option<Pipeline>,
    /// D-088's diffuse bounce rays (`diffuse_trace_main`), with ray queries.
    pipeline_diffuse_trace: Option<Pipeline>,
    /// The lamps' shadow rays and the filter of their share (D-065): devices with ray queries
    /// only.
    pipeline_lamp_shadows: Option<[Pipeline; 3]>,
    /// The mirror and shadow rays another pass asks for (issue #105): devices with ray queries
    /// only.
    pipeline_requested: Option<Pipeline>,
    /// Per class, the tiles that show it, and every class's dispatch ([`create_shading_tiles`]).
    shading_tiles: [GraphBuffer; 2],
    /// `FORGE_HASH_RESOLVE=1` (#277): hashes of what the shading reads and of the colour after
    /// each shading pass, in the log ("resolve hashes"); with `FORGE_HASH_TILES=PATH` too, a
    /// hash per 8×8 tile of the standard pass's colour, frame after frame, appended to PATH.
    resolve_hasher: Option<crate::debug_hash::ImageHasher>,
    /// The two depth pyramids ([`create_pyramids`]).
    hzb: [GraphImage; 2],
    /// The previous frame's culling view and pyramid, when pass 1 can test against them (not
    /// after a resize, nor with occlusion off). A `Cell`: set while declaring a frame.
    prev: Cell<Option<PrevCull>>,
    /// D-108's shadow rings, once asked for.
    rings: Option<ShadowRingsGpu>,
    ring_cache: RefCell<crate::shadow_rings::RingCache>,
    ring_frame: Cell<u64>,
    /// What the world changed since the last frame, for the rings' tiles: centre and radius.
    ring_changes: RefCell<Vec<(DVec3, f64)>>,
    /// The rings' list capacities once a draw found the camera's too small: work, visible.
    ring_lists: Cell<[u32; 2]>,
    /// The reflection cubes' GPU side, made when a scene first gives cubes.
    cubes: Option<ReflectionCubes>,
    /// The cubes' state.
    cube_set: RefCell<crate::reflection_cubes::CubeSet>,
    /// What changed in the scene since the cubes last looked, in the scene's frame.
    cube_changes: RefCell<Vec<(Vec3, f32)>>,
    /// Whether misses read the cubes (`r.reflections.cubes`).
    pub cubes_on: bool,
    /// The faces a frame may draw (`r.reflections.cube_budget`).
    pub cube_budget: usize,
    /// Whether, with no probes, a room's ambient light comes from its cube (`r.gi.cube_ambient`).
    pub cube_ambient: bool,
    /// Whether a room's cube lights the room through its openings (`r.gi.portals`, #417): the
    /// daylight a window or a door lets in lands on what stands by it. Off: the cube spreads it
    /// evenly, as it sees it from the room's middle. A change redraws the cubes.
    pub cube_portals: bool,
    /// Whether a room keeps eight openings, of which the four that bring the most light stand
    /// (`r.gi.portals_by_light`, #466). Off: its four largest, as before. A change redraws the
    /// cubes.
    pub cube_portals_by_light: bool,
    /// Whether, in the tier the cubes light ([`Self::cube_streets`]), the sky an opening that
    /// leads outdoors lets in is held to the mean of the sky over the half-space the opening faces
    /// (`r.gi.portals_sky`, #460). A cube's point can look through a window straight at the glow
    /// round a low sun: taken as the window's light on every side, it lit the room at twice a path
    /// tracer's level, and yellow. Off: the sky as the cube's point sees it. A change redraws the
    /// cubes.
    pub cube_sky_mean: bool,
    /// Whether this frame's ambient light has the near light from the screen over it.
    pub screen_gi_on: bool,
    /// Whether, nothing else lighting them, the streets get cubes where the camera has been.
    pub cube_streets: bool,
    /// This frame's atlas in its graph, for the reflections' pass.
    cube_atlas: Cell<Option<ImageHandle>>,
    /// The frame's block for the shadow rings, which a cube's starts from; and the lists' sizes.
    ring_base: Cell<Option<(GpuFrame, [u32; 2])>>,
    /// The lamps' shadow atlas (D-108).
    lamp_atlas: RefCell<crate::shadow_atlas::LampAtlas>,
    /// Whether the rings' mode shadows the lamps through it (`r.shadows.atlas`).
    pub atlas_on: bool,
    /// Whether the atlas ran last frame: turned on again, it starts afresh.
    atlas_ran: Cell<bool>,
    /// The faces a frame may draw of it (`r.shadows.atlas_budget`).
    pub atlas_budget: usize,
    /// The faces a frame may lay again with movers over them (`r.shadows.atlas_movers`).
    pub atlas_mover_budget: usize,
    /// The heights seen from above and the light gathered against them (D-108 step 6), once
    /// asked for.
    heights: Option<HeightsGpu>,
    /// Their levels' tiles, planned as rings under a sun straight up.
    height_cache: RefCell<crate::shadow_rings::RingCache>,
    /// The plants' tops' (#418).
    crown_cache: RefCell<crate::shadow_rings::RingCache>,
    /// The plants' undersides' level, planned as the crowns' from below (#421).
    underside_cache: RefCell<crate::shadow_rings::RingCache>,
    /// Whether, with no probes, the open sky's light is what the heights leave of it
    /// (`r.gi.heights`). Needs the shadow rings, whose chains draw the heights.
    pub height_light_on: bool,
    /// Its settings (`r.gi.heights_*`).
    pub height_settings: crate::height_light::HeightLightSettings,
    /// This frame's gathered light for the camera's resolve, once
    /// [`Self::gather_height_light`] has run.
    height_light_frame: Cell<Option<crate::height_light::HeightLightImages>>,
    /// Frames more to go round the rings' tiles since cluster pages last came in.
    ring_refresh: Cell<u32>,
    /// Whether the shadow rings give the sun's shadow (`r.shadows.mode`).
    pub shadow_rings: bool,
    /// Whether a denoiser reads them through [`Self::trace_sun_shadow`]: else they filter it
    /// themselves.
    pub ring_denoised: bool,
    /// Their filter (`r.shadows.*`).
    pub ring_filter: crate::shadow_rings::RingFilter,
    /// How many rectangles a frame may draw of them for moves and changes.
    pub ring_budget: usize,
    /// The LOD error a ring's casters may show, texels.
    pub ring_lod: f32,
    /// Entries each of the cluster culls' work lists holds (transients of the frame's graph,
    /// #78: [`cull_groups`]).
    work_target: u32,
    /// The software rasteriser's samples (see [`create_vis64`]), with it.
    vis64: Option<GraphBuffer>,
    /// [`SwRaster::Auto`]'s state: the recent frames held enough dense triangles.
    sw_auto_on: bool,
    /// [`InstanceOcclusion::Auto`]'s state: most instances in the frustum were hidden lately.
    instance_auto_on: bool,
    /// The target size.
    extent: vk::Extent2D,
    frame_buffers: Vec<Buffer>,
    /// The per-frame counters (`FrameStats`): cleared and counted on the GPU in device-local
    /// memory, then copied into this frame slot's host-cached readback.
    stats: GraphBuffer,
    stats_readback: Vec<GraphBuffer>,
    /// The textures' feedback (#385, `FORGE_TEXTURE_FEEDBACK=1`): which level of each texture the
    /// frame's surfaces want, summed over the run.
    texture_feedback: Option<feedback::TextureFeedback>,
    /// The shader file its entry is compiled from.
    texture_feedback_shading: &'static str,
    /// What pixels of the camera's view show (#409), once asked for
    /// ([`MeshletRenderer::enable_picking`]).
    picker: Option<pick::Picker>,
    /// Slots of the visible-cluster list, its raster lists and, on the fallback path, its draw
    /// commands, transients of the frame's graph (#78; see [`MeshletRenderer::begin_frame`]).
    visible_target: u32,
    /// Slots of the list of the clusters pass 1 leaves to pass 2 (issue #92), a transient.
    rejects_target: u32,
    /// [`VISIBLE_MAX_CAPACITY`], or less when the fallback's `maxDrawIndirectCount` or the mesh
    /// path's `maxMeshWorkGroupTotalCount` is lower.
    visible_max: u32,
    /// Direction *to* the sun (world space), used by the visibility resolve.
    pub sun_dir: Vec3,
    /// Illuminance of the sun at the scene, in lux (the rocks return albedo × E / π).
    pub sun_illuminance: f32,
    /// What the diffuse rays (the bounce, the probes, SHaRC, NRC) meet of a glow, times this; a
    /// mirror's ray and the eye see it as it is. 1 by default, the same light. More: an authored
    /// scene whose neons light their rooms more than Forge's rays find of them (`Look::ray_glow`).
    pub ray_glow: f32,
    /// The sunlight's colour at the scene: (1, 0.96, 0.9) by default (the ballad's, in space);
    /// on a planet, the sun through the air.
    pub sun_color: Vec3,
    /// The sun disc's angular radius, radians: the shadow rays aim within it and TAA averages
    /// them into penumbrae (issue #54). 0 (the default) keeps the shadows hard.
    pub sun_angular_radius: f32,
    /// The first of the frame's lamps (they come nearest first) ReSTIR DI lights rather than the
    /// light lists, wherever this frame's ReSTIR light is there (D-065, #372): `Some(0)` every lamp
    /// (`--lamp-restir`, with [`LampShadows::restir_all`]); `Some(k)` the lists the `k` nearest and
    /// ReSTIR the rest, its light packed (`--lamp-restir-near`, [`crate::LampRestir::pack`]);
    /// `None` the lists every lamp, or ReSTIR the street lamps (`--street-restir`).
    pub lamp_restir_from: Option<u32>,
    /// The frame index the noise of soft shadows uses: TAA's frame modulo its jitter's period,
    /// so the pattern repeats with the jitter (set by the demo every frame).
    pub noise_frame: u32,
    /// The textures' mip bias in stops (0 by default): log2(render / output) when an upscaler
    /// draws smaller than it shows, so the textures keep the output's detail, as DLSS and FSR ask
    /// (D-070). 0 leaves every image as it was.
    pub texture_lod_bias: f32,
    /// A debug view of the standard rows' shading inputs (D-086, `r.show.input`): 0 none, 1 the
    /// diffuse albedo, 2 the roughness, 3 the metalness, 4 the normal, 5 the lobe's widening
    /// (Toksvig red, the geometry's green), 6 Fresnel's F0.
    pub show_input: u32,
    /// D-088's references for the diffuse light round each pixel (`r.gi.reference`), 32 rays a
    /// pixel: 0 none (the probes), 1 the near field to 2 m over the probes, 2 one bounce traced
    /// and the probes after, 3 two bounces, 4 a path without the probes, 5 to 8 that path stopped
    /// after 1 to 4 bounces with nothing after (Falcor's `BISTRO_BOUNCES`, #373).
    pub gi_reference: u32,
    /// D-088's diffuse bounce traced per pixel before the resolve (`r.gi.trace`,
    /// [`MeshletRenderer::trace_diffuse`]), in place of the probes' light and GTAO.
    pub gi_trace: bool,
    /// A standard pixel whose colour decals smooth it into the mirror rays' reach (a puddle on
    /// rough ground) traces a mirror ray at that roughness, as a smooth row's pixel does (#395,
    /// `r.reflections.decals`). On by default, for a scene one of whose decal kinds lays a
    /// roughness map (the others draw as before, to the bit); off, it takes the probes' dimmed sky
    /// as before.
    pub decal_mirrors: bool,
    /// Relief marched from the rows' height maps, and the micro-shadows (D-107).
    pub relief: crate::parallax::ReliefSettings,
    /// Whether rays test [`Visibility::fading`] instances stochastically against their D-106 drawn
    /// share (D-110, `r.rays.fade`, off by default until measured on the city flight).
    pub fade_rays: bool,
    /// Whether the cut-outs that grow fuller as they draw smaller do
    /// ([`forge_core::material::UvMapping::fuller_far`], `r.cutouts.fuller`): off draws them
    /// as their maps cut them, to compare.
    pub fuller_cutouts: bool,
}

/// What to draw this frame.
#[derive(Clone, Copy)]
pub struct DrawParams<'a> {
    /// The scene tables.
    pub scene: &'a MeshletScene,
    /// The drawing camera: camera-relative → clip (D-004), the camera at `cull.position`.
    pub view_proj: Mat4,
    /// The culling camera (equal to the drawing one unless frozen).
    pub cull: CullCamera,
    /// Where the drawn image sits relative to the culling camera's, in uv units (x right,
    /// y down): the temporal anti-aliasing jitter divided by the extent, or zero. The
    /// occlusion test reads the depth pyramid there.
    pub draw_jitter: Vec2,
    /// Projected LOD error a drawn cluster may have, in pixels (when `CullFlags::LOD` is set).
    pub lod_threshold_px: f32,
    /// Culling flags.
    pub flags: CullFlags,
    /// Target size.
    pub extent: vk::Extent2D,
    /// Wireframe.
    pub wireframe: bool,
    /// Pre-exposure the resolve multiplies the shaded luminance by (see `crate::exposure`).
    pub exposure: f32,
    /// When the software rasteriser draws the dense clusters.
    pub sw_raster: SwRaster,
    /// When the instances the previous pyramid hides wait for this frame's (issue #38).
    pub instance_occlusion: InstanceOcclusion,
    /// Cull the instances by cells of 64 first, in scenes of at least [`INSTANCE_CELLS_MIN`]
    /// instances whose cells are built ([`MeshletScene::build_cells`]; issue #38). Both ways
    /// give the same pixels.
    pub instance_cells: bool,
    /// Dense clusters: under [`SW_RASTER_MAX_PX`] across, with fewer pixels of bounding
    /// rectangle than this per triangle.
    pub sw_raster_area: f32,
}

/// The graph handles the cull and draw passes touch.
#[derive(Clone, Copy)]
struct MeshPassIo {
    /// The visibility buffer (colour attachment of the draws).
    visibility: ImageHandle,
    depth: ImageHandle,
    /// The pyramid pass 2 tests (built after pass 1, or the previous one when frozen).
    hzb: ImageHandle,
    /// The previous frame's pyramid, which pass 1 tests (none after a resize or with
    /// occlusion off).
    hzb_prev: Option<ImageHandle>,
    work: forge_gpu::BufferHandle,
    /// The root list, read by the cluster culls after the work items.
    roots: forge_gpu::BufferHandle,
    /// The cluster culls' status words.
    cluster_lookback: forge_gpu::BufferHandle,
    /// The resident cluster pages and the page table.
    pool: forge_gpu::BufferHandle,
    page_table: forge_gpu::BufferHandle,
    /// A streamed scene's page needs and this slot's readback of them.
    need: Option<forge_gpu::BufferHandle>,
    need_readback: Option<forge_gpu::BufferHandle>,
    /// With movers (#79): the instance table and its cells, which `movers/upload` and
    /// `movers/cell bounds` write this frame and the passes that read them declare.
    instances: Option<forge_gpu::BufferHandle>,
    cells: Option<forge_gpu::BufferHandle>,
    indirect: forge_gpu::BufferHandle,
    /// Each pass's draw grid and cluster count, and the cluster culls' tickets.
    clusters: forge_gpu::BufferHandle,
    /// The ordered appends' status words.
    lookback: forge_gpu::BufferHandle,
    /// The instances instance cull 1 deferred, behind instance cull 2's grid.
    deferred: forge_gpu::BufferHandle,
    /// The cell culls' grids and lists (issue #38).
    cell_list: forge_gpu::BufferHandle,
    /// The fallback's indexed draws.
    draws: Option<forge_gpu::BufferHandle>,
    /// The visible-cluster list of this frame slot.
    visible: forge_gpu::BufferHandle,
    /// Its raster lists.
    raster: forge_gpu::BufferHandle,
    /// The clusters pass 1 leaves to pass 2 (issue #92).
    rejects: forge_gpu::BufferHandle,
    /// Per instance, its crossing of its ladder this frame (D-075), in a scene with ladders.
    ladder: Option<forge_gpu::BufferHandle>,
    /// The software rasteriser's samples, when it runs this frame.
    vis64: Option<forge_gpu::BufferHandle>,
    stats: forge_gpu::BufferHandle,
    /// This frame slot's copy of the counters for the host.
    stats_readback: forge_gpu::BufferHandle,
}

impl MeshletRenderer {
    /// Compiles the pipelines and creates the depth resources for `extent`. The path follows
    /// the device: mesh shaders when it has them, the indirect-count fallback otherwise
    /// (which needs 8-bit index buffers). The software rasteriser needs 64-bit atomics on
    /// storage buffers (and stores from fragment shaders, for its merge); without them every
    /// cluster is drawn in hardware.
    pub fn new(
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        extent: vk::Extent2D,
    ) -> Result<Self> {
        Self::with_shading(device, shaders, extent, "meshlet.slang")
    }

    /// A renderer for an impostor's bake ([`crate::impostor::ImpostorBake`]): its shading
    /// passes compiled from `meshlet_bake.slang`, which answers [`CullFlags::BAKE_ALBEDO`] and
    /// [`CullFlags::BAKE_NORMAL`]. The frame's own renderers never carry that code (#349).
    pub fn for_bake(
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        extent: vk::Extent2D,
    ) -> Result<Self> {
        Self::with_shading(device, shaders, extent, "meshlet_bake.slang")
    }

    /// [`Self::new`], its shading passes from `shading`.
    fn with_shading(
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        extent: vk::Extent2D,
        shading: &'static str,
    ) -> Result<Self> {
        let path = if device.features().mesh_shader {
            GeometryPath::MeshShader
        } else {
            GeometryPath::IndirectCount
        };
        if path == GeometryPath::IndirectCount && !device.features().index_type_uint8 {
            return Err(forge_gpu::GpuError::Unsupported(format!(
                "{} has neither mesh shaders nor 8-bit index buffers \
                 (VK_KHR_index_type_uint8) for the meshlet fallback",
                device.name()
            )));
        }
        let (geometry_entry, geometry_stage, fragment_entry) = match path {
            GeometryPath::MeshShader => ("mesh_main", ShaderStage::Mesh, "frag_main"),
            GeometryPath::IndirectCount => {
                ("vertex_main", ShaderStage::Vertex, "frag_fallback_main")
            }
        };
        let geometry = device.create_shader_module(
            &shaders.compile("meshlet.slang", geometry_entry, geometry_stage)?,
            geometry_entry,
        )?;
        let frag = device.create_shader_module(
            &shaders.compile("meshlet.slang", fragment_entry, ShaderStage::Fragment)?,
            fragment_entry,
        )?;
        let hzb = device.create_shader_module(
            &shaders.compile("hzb.slang", "hzb_main", ShaderStage::Compute)?,
            "hzb",
        )?;
        let cull = device.create_shader_module(
            &shaders.compile("meshlet.slang", "cull_main", ShaderStage::Compute)?,
            "instance cull",
        )?;
        let cull_deferred = device.create_shader_module(
            &shaders.compile("meshlet.slang", "cull_deferred_main", ShaderStage::Compute)?,
            "instance cull 2",
        )?;
        let cell_cull = device.create_shader_module(
            &shaders.compile("meshlet.slang", "cell_cull_main", ShaderStage::Compute)?,
            "cell cull",
        )?;
        let cell_cull_deferred = device.create_shader_module(
            &shaders.compile(
                "meshlet.slang",
                "cell_cull_deferred_main",
                ShaderStage::Compute,
            )?,
            "cell cull 2",
        )?;
        let cluster_cull = device.create_shader_module(
            &shaders.compile("meshlet.slang", "cluster_cull_main", ShaderStage::Compute)?,
            "cluster cull",
        )?;
        let cluster_cull_streamed = device.create_shader_module(
            &shaders.compile(
                "meshlet.slang",
                "cluster_cull_streamed_main",
                ShaderStage::Compute,
            )?,
            "cluster cull (streamed)",
        )?;
        // The cut-outs' raster (#171): the clusters of cut-out or double-sided rows, no face
        // culled, their fragments tested (`cutout_kept` in the shader).
        let (cutout_geometry_entry, cutout_fragment_entry) = match path {
            GeometryPath::MeshShader => ("mesh_cutout_main", "frag_cutout_main"),
            GeometryPath::IndirectCount => ("vertex_cutout_main", "frag_fallback_cutout_main"),
        };
        let cutout_geometry = device.create_shader_module(
            &shaders.compile("meshlet.slang", cutout_geometry_entry, geometry_stage)?,
            cutout_geometry_entry,
        )?;
        let cutout_frag = device.create_shader_module(
            &shaders.compile(
                "meshlet.slang",
                cutout_fragment_entry,
                ShaderStage::Fragment,
            )?,
            cutout_fragment_entry,
        )?;
        let make_pipeline = |stages: [(vk::ShaderModule, &str); 2],
                             cull_mode: vk::CullModeFlags,
                             wireframe: bool,
                             name: &str| {
            let [geometry, fragment] = stages;
            let color_formats = &[vk::Format::R32_UINT];
            let push_constant_bytes = std::mem::size_of::<Push>() as u32;
            match path {
                GeometryPath::MeshShader => device.create_mesh_pipeline(&MeshPipelineDesc {
                    task: None,
                    mesh: geometry,
                    fragment,
                    color_formats,
                    depth_format: Some(vk::Format::D32_SFLOAT),
                    push_constant_bytes,
                    cull_mode,
                    wireframe,
                    depth_test: true,
                    name,
                }),
                GeometryPath::IndirectCount => device.create_vertex_pipeline(&VertexPipelineDesc {
                    vertex: geometry,
                    fragment,
                    color_formats,
                    depth_format: Some(vk::Format::D32_SFLOAT),
                    push_constant_bytes,
                    cull_mode,
                    wireframe,
                    depth_test: true,
                    alpha_blend: false,
                    premultiplied: false,
                    name,
                }),
            }
        };
        let stages = [(geometry, geometry_entry), (frag, fragment_entry)];
        let pipeline_solid = make_pipeline(stages, vk::CullModeFlags::BACK, false, "meshlets")?;
        let pipeline_wire = make_pipeline(stages, vk::CullModeFlags::BACK, true, "meshlets wire")?;
        let pipeline_cutouts = make_pipeline(
            [
                (cutout_geometry, cutout_geometry_entry),
                (cutout_frag, cutout_fragment_entry),
            ],
            vk::CullModeFlags::NONE,
            false,
            "meshlet cut-outs",
        )?;
        let pipeline_hzb = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (hzb, "hzb_main"),
            push_constant_bytes: std::mem::size_of::<HzbPush>() as u32,
            name: "hzb build",
        })?;
        let pipeline_cull = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (cull, "cull_main"),
            push_constant_bytes: std::mem::size_of::<Push>() as u32,
            name: "instance cull + LOD window",
        })?;
        let pipeline_cull_deferred = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (cull_deferred, "cull_deferred_main"),
            push_constant_bytes: std::mem::size_of::<Push>() as u32,
            name: "instance cull 2 (occlusion)",
        })?;
        let pipeline_cell_cull = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (cell_cull, "cell_cull_main"),
            push_constant_bytes: std::mem::size_of::<Push>() as u32,
            name: "cell cull",
        })?;
        let pipeline_cell_cull_deferred = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (cell_cull_deferred, "cell_cull_deferred_main"),
            push_constant_bytes: std::mem::size_of::<Push>() as u32,
            name: "cell cull 2 (occlusion)",
        })?;
        let pipeline_cluster_cull = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (cluster_cull, "cluster_cull_main"),
            push_constant_bytes: std::mem::size_of::<Push>() as u32,
            name: "cluster cull",
        })?;
        let pipeline_cluster_cull_streamed =
            device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (cluster_cull_streamed, "cluster_cull_streamed_main"),
                push_constant_bytes: std::mem::size_of::<Push>() as u32,
                name: "cluster cull (streamed)",
            })?;
        let (pipeline_sw_raster, pipeline_merge) = if device.features().int64_atomics {
            let (raster, merge) = Self::software_pipelines(device, shaders)?;
            (Some(raster), Some(merge))
        } else {
            tracing::info!("no 64-bit buffer atomics: software rasteriser off");
            (None, None)
        };
        // The shading passes share their push constants.
        let shading_pipeline = |entry: &str, name: &str| -> Result<Pipeline> {
            let start = std::time::Instant::now();
            let code = shaders.compile(shading, entry, ShaderStage::Compute)?;
            let compiled = start.elapsed();
            let module = device.create_shader_module(&code, name)?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: std::mem::size_of::<ResolvePush>() as u32,
                name,
            });
            device.destroy_shader_module(module);
            // Where a start's time goes after a shader's change (#348): the compiler's part
            // (nothing from its cache) and the driver's (nothing from its own), said when
            // either takes half a second.
            let driver = start.elapsed().saturating_sub(compiled);
            if driver.as_millis() >= 500 || compiled.as_millis() >= 500 {
                tracing::info!(
                    name,
                    compile_ms = compiled.as_millis() as u64,
                    driver_ms = driver.as_millis() as u64,
                    "a shading pipeline made"
                );
            }
            pipeline
        };
        // With ray queries, the variants that trace the sun's shadows when a scene has a TLAS.
        let rt = device.features().ray_query;
        let entry = |plain: &'static str, traced: &'static str| if rt { traced } else { plain };
        // The four made side by side: after an edit of meshlet.slang the driver takes seconds
        // over each, and one after another they took 26 s of the start (#348). All four, whatever
        // the scene's rows: made only for the classes a scene's table has (2026-12-12), the
        // standard class's with the renderer and the others once the scene is known, a cold start
        // of the village took 88 s where the four together take 68: two waits in a row, and its
        // table holds stock ice and jelly rows no instance draws.
        let made = std::thread::scope(|scope| {
            let shading_pipeline = &shading_pipeline;
            [
                (
                    entry("resolve_standard_main", "resolve_standard_rt_main"),
                    "shading standard",
                ),
                (
                    entry("resolve_ice_main", "resolve_ice_rt_main"),
                    "shading ice",
                ),
                (
                    entry("resolve_layered_main", "resolve_layered_rt_main"),
                    "shading layered",
                ),
                (
                    entry("resolve_jelly_main", "resolve_jelly_rt_main"),
                    "shading jelly",
                ),
            ]
            .map(|(entry, name)| {
                std::thread::Builder::new()
                    .name(name.to_owned())
                    .spawn_scoped(scope, move || shading_pipeline(entry, name))
            })
            .map(|thread| {
                thread?
                    .join()
                    .unwrap_or_else(|e| std::panic::resume_unwind(e))
            })
        });
        let [standard, ice, layered, jelly] = made;
        let pipeline_resolve = [standard?, ice?, layered?, jelly?];
        let pipeline_reflections = if rt {
            Some(shading_pipeline("reflections_main", "shading reflections")?)
        } else {
            None
        };
        let pipeline_sun_shadow = if rt {
            let entry = "sun_shadow_trace_main";
            let module = device.create_shader_module(
                &shaders.compile("meshlet.slang", entry, ShaderStage::Compute)?,
                "sun shadow rays",
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: std::mem::size_of::<SunShadowPush>() as u32,
                name: "sun shadow rays",
            });
            device.destroy_shader_module(module);
            Some(pipeline?)
        } else {
            None
        };
        let lamp_pipeline = |entry: &'static str, name: &'static str| -> Result<Pipeline> {
            let module = device.create_shader_module(
                &shaders.compile("meshlet.slang", entry, ShaderStage::Compute)?,
                name,
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: std::mem::size_of::<LampShadowPush>() as u32,
                name,
            });
            device.destroy_shader_module(module);
            pipeline
        };
        let pipeline_diffuse_trace = if rt {
            let entry = "diffuse_trace_main";
            let module = device.create_shader_module(
                &shaders.compile("meshlet.slang", entry, ShaderStage::Compute)?,
                "diffuse bounce rays",
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: std::mem::size_of::<DiffuseTracePush>() as u32,
                name: "diffuse bounce rays",
            });
            device.destroy_shader_module(module);
            Some(pipeline?)
        } else {
            None
        };
        let pipeline_lamp_shadows = if rt {
            Some([
                lamp_pipeline("lamp_rays_main", "lamp shadow rays")?,
                lamp_pipeline("lamp_filter_main", "lamp shadow filter")?,
                lamp_pipeline("lamp_spread_main", "lamp shadow spread")?,
            ])
        } else {
            None
        };
        let pipeline_requested = if rt {
            let entry = "requested_rays_main";
            let module = device.create_shader_module(
                &shaders.compile("meshlet.slang", entry, ShaderStage::Compute)?,
                "requested rays",
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: std::mem::size_of::<RequestedRaysPush>() as u32,
                name: "requested rays",
            });
            device.destroy_shader_module(module);
            Some(pipeline?)
        } else {
            None
        };
        for module in [
            geometry,
            frag,
            cutout_geometry,
            cutout_frag,
            hzb,
            cull,
            cull_deferred,
            cell_cull,
            cell_cull_deferred,
            cluster_cull,
            cluster_cull_streamed,
        ] {
            device.destroy_shader_module(module);
        }
        // The movers (#79): their cells' bounds every frame, and their motion vectors.
        let compute_pipeline = |entry: &str, push: usize, name: &str| -> Result<Pipeline> {
            let module = device.create_shader_module(
                &shaders.compile("meshlet.slang", entry, ShaderStage::Compute)?,
                name,
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: push as u32,
                name,
            });
            device.destroy_shader_module(module);
            pipeline
        };
        let pipeline_cell_bounds = compute_pipeline(
            "cell_bounds_main",
            std::mem::size_of::<CellBoundsPush>(),
            "mover cell bounds",
        )?;
        let pipeline_mover_motion = compute_pipeline(
            "mover_motion_main",
            std::mem::size_of::<u64>(),
            "mover motion",
        )?;
        let pipeline_thin_mask = compute_pipeline(
            "thin_mask_main",
            std::mem::size_of::<ThinMaskPush>(),
            "thin mask",
        )?;
        // The skinned meshes (#165): their vertices every frame.
        let pipeline_skin = {
            let module = device.create_shader_module(
                &shaders.compile("skin.slang", "skin_main", ShaderStage::Compute)?,
                "skin",
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, "skin_main"),
                push_constant_bytes: std::mem::size_of::<SkinPush>() as u32,
                name: "skin",
            });
            device.destroy_shader_module(module);
            pipeline?
        };
        let mover_motion_blocks = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                device.create_buffer(BufferDesc {
                    size: std::mem::size_of::<GpuMoverMotion>() as u64,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("mover motion {i}"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let hzb = create_pyramids(device, extent)?;
        let vis64 = pipeline_sw_raster
            .is_some()
            .then(|| create_vis64(device, extent))
            .transpose()?;
        let frame_buffers = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                device.create_buffer(BufferDesc {
                    size: FRAME_BLOCK_STRIDE * 2,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("meshlet frame {i}"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        // The culls count with atomics in device-local memory; the host reads a copy in cached
        // memory (reading host-visible video memory through Resizable BAR is slow for the CPU).
        let stats = GraphBuffer::new(device.create_buffer(BufferDesc {
            size: STATS_BYTES,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::TRANSFER_DST,
            location: MemoryLocation::GpuOnly,
            category: MemoryCategory::Work,
            name: "meshlet stats",
        })?);
        let stats_readback = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                let b = device.create_buffer(BufferDesc {
                    size: STATS_BYTES,
                    usage: vk::BufferUsageFlags::TRANSFER_DST,
                    location: MemoryLocation::GpuToCpu,
                    category: MemoryCategory::Transfer,
                    name: &format!("meshlet stats readback {i}"),
                })?;
                b.write(0, &[0_u32; STAT_COUNT]);
                Ok(GraphBuffer::new(b))
            })
            .collect::<Result<Vec<_>>>()?;
        // One mesh workgroup per hardware-drawn cluster: the list stays within what one draw
        // may launch (issue #67), as the fallback's within its indirect draw count.
        let visible_max = match path {
            GeometryPath::MeshShader => device.mesh_limits().map_or(VISIBLE_MAX_CAPACITY, |l| {
                VISIBLE_MAX_CAPACITY.min(l.max_total_work_groups)
            }),
            GeometryPath::IndirectCount => {
                VISIBLE_MAX_CAPACITY.min(device.limits().max_draw_indirect_count)
            }
        };
        let visible_target = VISIBLE_INITIAL_CAPACITY.min(visible_max);
        tracing::info!(
            path = path.name(),
            visible_capacity = visible_target,
            "meshlet renderer ready"
        );
        Ok(Self {
            device: Arc::clone(device),
            path,
            grass: None,
            grass_clock: Cell::new([0.0; 2]),
            pipeline_solid,
            pipeline_wire,
            pipeline_cutouts,
            pipeline_hzb,
            pipeline_cull,
            pipeline_cull_deferred,
            pipeline_cell_bounds,
            pipeline_mover_motion,
            pipeline_thin_mask,
            pipeline_skin,
            mover_motion_blocks,
            pipeline_cell_cull,
            pipeline_cell_cull_deferred,
            pipeline_cluster_cull,
            pipeline_cluster_cull_streamed,
            pipeline_sw_raster,
            pipeline_merge,
            pipeline_resolve,
            pipeline_reflections,
            screen_reflections: None,
            reflections_on_screen: false,
            screen_steps: 64,
            screen_thickness: 0.6,
            pipeline_sun_shadow,
            pipeline_diffuse_trace,
            pipeline_lamp_shadows,
            pipeline_requested,
            shading_tiles: create_shading_tiles(device, extent)?,
            resolve_hasher: std::env::var_os("FORGE_HASH_RESOLVE")
                .is_some_and(|v| v != "0")
                .then(|| crate::debug_hash::ImageHasher::new(device, shaders))
                .transpose()?,
            hzb,
            prev: Cell::new(None),
            rings: None,
            ring_cache: RefCell::new(crate::shadow_rings::RingCache::new()),
            ring_frame: Cell::new(0),
            ring_changes: RefCell::new(Vec::new()),
            ring_lists: Cell::new([0; 2]),
            cubes: None,
            cube_set: RefCell::new(crate::reflection_cubes::CubeSet::new()),
            cube_changes: RefCell::new(Vec::new()),
            cubes_on: true,
            cube_budget: 1,
            cube_ambient: true,
            cube_portals: true,
            cube_portals_by_light: true,
            cube_sky_mean: true,
            cube_streets: false,
            screen_gi_on: false,
            cube_atlas: Cell::new(None),
            ring_base: Cell::new(None),
            lamp_atlas: RefCell::new(crate::shadow_atlas::LampAtlas::new()),
            atlas_on: true,
            atlas_ran: Cell::new(false),
            atlas_budget: 6,
            atlas_mover_budget: 8,
            heights: None,
            height_cache: RefCell::new(crate::shadow_rings::RingCache::heights()),
            crown_cache: RefCell::new(crate::shadow_rings::RingCache::crowns()),
            underside_cache: RefCell::new(crate::shadow_rings::RingCache::crowns()),
            height_light_on: false,
            height_settings: crate::height_light::HeightLightSettings::default(),
            height_light_frame: Cell::new(None),
            ring_refresh: Cell::new(0),
            shadow_rings: false,
            ring_denoised: false,
            ring_filter: crate::shadow_rings::RingFilter::default(),
            ring_budget: 6,
            ring_lod: 1.0,
            work_target: WORK_INITIAL_CAPACITY,
            vis64,
            sw_auto_on: false,
            instance_auto_on: false,
            extent,
            frame_buffers,
            stats,
            stats_readback,
            texture_feedback: feedback::TextureFeedback::from_env(device, shaders, shading)?,
            texture_feedback_shading: shading,
            picker: None,
            visible_target,
            rejects_target: REJECTS_INITIAL_CAPACITY,
            visible_max,
            sun_dir: Vec3::new(0.4, 1.0, 0.3).normalize(),
            sun_illuminance: crate::starfield::SUN_ILLUMINANCE_1AU,
            ray_glow: 1.0,
            sun_color: Vec3::new(1.0, 0.96, 0.9),
            sun_angular_radius: 0.0,
            lamp_restir_from: None,
            noise_frame: 0,
            texture_lod_bias: 0.0,
            show_input: 0,
            gi_reference: 0,
            gi_trace: false,
            decal_mirrors: true,
            relief: crate::parallax::ReliefSettings::default(),
            fade_rays: false,
            fuller_cutouts: true,
        })
    }

    /// The software rasteriser (compute) and its merge (a full-screen triangle, or a rectangle
    /// per software cluster, writing the visibility buffer and the depth).
    fn software_pipelines(
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
    ) -> Result<(Pipeline, Pipeline)> {
        let raster = device.create_shader_module(
            &shaders.compile("meshlet.slang", "sw_raster_main", ShaderStage::Compute)?,
            "software raster",
        )?;
        let merge_vertex = device.create_shader_module(
            &shaders.compile("meshlet.slang", "merge_vert_main", ShaderStage::Vertex)?,
            "software raster merge",
        )?;
        let merge_fragment = device.create_shader_module(
            &shaders.compile("meshlet.slang", "merge_main", ShaderStage::Fragment)?,
            "software raster merge",
        )?;
        let pipelines = device
            .create_compute_pipeline(&ComputePipelineDesc {
                shader: (raster, "sw_raster_main"),
                push_constant_bytes: std::mem::size_of::<Push>() as u32,
                name: "software raster",
            })
            .and_then(|raster| {
                let merge = device.create_fullscreen_pipeline(&FullscreenPipelineDesc {
                    vertex: (merge_vertex, "merge_vert_main"),
                    fragment: (merge_fragment, "merge_main"),
                    color_formats: &[vk::Format::R32_UINT],
                    push_constant_bytes: std::mem::size_of::<Push>() as u32,
                    alpha_blend: false,
                    depth_test: Some(vk::Format::D32_SFLOAT),
                    depth_write: true,
                    name: "software raster merge",
                })?;
                Ok((raster, merge))
            });
        for module in [raster, merge_vertex, merge_fragment] {
            device.destroy_shader_module(module);
        }
        pipelines
    }

    /// The push constants of the meshlet pipelines for the frame block at `frame_address`.
    fn push(&self, frame_address: u64) -> Push {
        Push {
            frame: frame_address,
            vis64: self.vis64.as_ref().map_or(0, |b| b.address()),
            target_width: self.extent.width,
            depth_image: 0,
            vis_image: 0,
            pad: 0,
        }
    }

    /// Whether this frame rasterises its dense clusters in compute: asked for (or, in
    /// [`SwRaster::Auto`], worth it lately), available on the device, and neither a frozen
    /// culling camera (the routing sizes clusters with it, and it may be far from the drawing
    /// camera) nor wireframe.
    pub fn software_raster(&self, params: &DrawParams<'_>) -> bool {
        let wanted = match params.sw_raster {
            SwRaster::Off => false,
            SwRaster::Auto => self.sw_auto_on,
            SwRaster::On => true,
        };
        wanted
            && self.pipeline_sw_raster.is_some()
            && !params.flags.has(CullFlags::FREEZE)
            && !params.wireframe
    }

    /// Whether this frame's instance cull 1 defers the instances the previous pyramid hides to
    /// instance cull 2 (issue #38): asked for (or, in [`InstanceOcclusion::Auto`], worth it
    /// lately), with occlusion on.
    pub fn instance_occlusion(&self, params: &DrawParams<'_>) -> bool {
        let wanted = match params.instance_occlusion {
            InstanceOcclusion::Off => false,
            InstanceOcclusion::Auto => self.instance_auto_on,
            InstanceOcclusion::On => true,
        };
        wanted && params.flags.has(CullFlags::OCCLUSION)
    }

    /// Whether this frame culls the instances by cells of 64 first (issue #38): asked for, the
    /// cells built, and the scene large enough ([`INSTANCE_CELLS_MIN`]).
    pub fn instance_cells(&self, params: &DrawParams<'_>) -> bool {
        params.instance_cells
            && params.scene.cells_built
            && params.scene.instance_count >= INSTANCE_CELLS_MIN
    }

    /// How the visible clusters are drawn on this device.
    pub fn path(&self) -> GeometryPath {
        self.path
    }

    /// Recreates the depth pyramids and the software rasteriser's samples. The device must be
    /// idle. The next frame's pass 1 has no previous pyramid and draws nothing; pass 2 draws
    /// everything visible.
    pub fn resize(&mut self, extent: vk::Extent2D) -> Result<()> {
        self.hzb = create_pyramids(&self.device, extent)?;
        self.prev.set(None);
        if self.vis64.is_some() {
            self.vis64 = Some(create_vis64(&self.device, extent)?);
        }
        self.shading_tiles = create_shading_tiles(&self.device, extent)?;
        self.extent = extent;
        Ok(())
    }

    /// Size of the depth pyramids' level 0.
    pub fn hzb_extent(&self) -> vk::Extent2D {
        self.hzb[0].extent()
    }

    /// Draws grass near the camera from `map` (#300, D-075, [`crate::grass`]), or none: the blades
    /// over every frame's clusters, rebuilt by the resolve.
    pub fn set_grass(
        &mut self,
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        map: Option<(&crate::grass::GrassMap, crate::grass::GrassSettings)>,
    ) -> Result<()> {
        self.grass = match map {
            Some((map, settings)) => Some(crate::grass::Grass::new(
                device,
                shaders,
                map,
                settings,
                self.path,
                std::mem::size_of::<GpuMoverMotion>() as u64,
            )?),
            None => None,
        };
        Ok(())
    }

    /// The grass's sway time for the next frame, seconds (the game's clock: a fixed step's gives
    /// the same blades run to run); the one before it moves the blades' pixels
    /// ([`Self::grass_motion`]).
    pub fn set_grass_time(&self, seconds: f32) {
        let [now, _] = self.grass_clock.get();
        self.grass_clock.set([seconds, now]);
    }

    /// Writes the grass blades' motion in the wind over the camera's into `motion` (#300,
    /// `grass_motion_main`), as [`Self::mover_motion`] does the movers'. Nothing without grass or
    /// wind.
    #[allow(clippy::too_many_arguments)]
    pub fn grass_motion<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        targets: &DrawTargets,
        motion: ImageHandle,
        view_proj: Mat4,
        previous_from_current: Mat4,
        jitter: Vec2,
    ) {
        let Some(grass) = self.grass.as_ref().filter(|g| g.wind() != Vec2::ZERO) else {
            return;
        };
        let (pipeline, block) = grass.motion(slot.index);
        let address = block.address();
        let frame = self.frame_address(slot);
        let extent = self.extent;
        let (visibility, depth) = (targets.visibility, targets.depth);
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        graph
            .pass("grass/motion")
            .image(visibility, ImageAccess::Sampled(compute))
            .image(depth, ImageAccess::Sampled(compute))
            .image(motion, ImageAccess::StorageReadWrite(compute))
            .run(move |resources, commands| {
                block.write(
                    0,
                    &[GpuMoverMotion {
                        relative_from_clip: view_proj.inverse().to_cols_array(),
                        previous_from_relative: (previous_from_current * view_proj).to_cols_array(),
                        frame,
                        previous: 0,
                        visibility: resources.sampled(visibility).0,
                        depth: resources.sampled(depth).0,
                        motion: resources.storage(motion, 0).0,
                        first: 0,
                        count: 0,
                        width: extent.width,
                        height: extent.height,
                        jitter: jitter.to_array(),
                        skinned: 0,
                        skin_clusters: 0,
                        skin_previous: 0,
                        pad: [0; 2],
                    }],
                );
                commands.bind_pipeline(pipeline);
                commands.push_constants(pipeline, &address);
                commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
                Ok(())
            });
    }

    /// The device address of frame slot `slot`'s `Frame` block (`meshlet.slang`), written by
    /// [`MeshletRenderer::draw`]: the scene's tables, its TLAS and the sun, for passes that
    /// trace the scene outside the renderer ([`crate::Probes::update`]).
    pub fn frame_address(&self, slot: FrameSlot) -> u64 {
        self.frame_buffers[slot.index].address()
    }

    /// Sizes the visible-cluster list for `clusters` before the first frame that needs them
    /// (at most [`VISIBLE_MAX_CAPACITY`]), for a caller that knows its demand: with LOD off a
    /// frame lists at most [`MeshletScene::finest_clusters`]. Without it the list only grows
    /// after a frame has dropped clusters, which leaves holes in the frames in flight until
    /// then and, through the automatic exposure, a trace in the images that follow.
    pub fn reserve_visible(&mut self, clusters: u64) {
        let target = clusters.min(u64::from(self.visible_max)) as u32;
        if target > self.visible_target {
            tracing::info!(
                from = self.visible_target,
                to = target,
                list_mib = %format_args!("{:.1}", f64::from(target) * 8.0 / f64::from(1 << 20)),
                "visible-cluster list reserved"
            );
            self.visible_target = target;
        }
    }

    /// Turns on the textures' feedback, for a scene that streams its textures by need (D-105,
    /// [`MeshletScene::set_texture_stream`]).
    pub fn enable_texture_feedback(
        &mut self,
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
    ) -> Result<()> {
        if self.texture_feedback.is_none() {
            self.texture_feedback = Some(feedback::TextureFeedback::new(
                device,
                shaders,
                self.texture_feedback_shading,
            )?);
        }
        Ok(())
    }

    /// Makes the pass that says what a pixel shows (#409): one more entry of the renderer's
    /// shader file compiled, the first time. Before [`MeshletRenderer::request_picks`].
    pub fn enable_picking(&mut self, device: &Arc<Device>, shaders: &ShaderCompiler) -> Result<()> {
        if self.picker.is_none() {
            self.picker = Some(pick::Picker::new(
                device,
                shaders,
                self.texture_feedback_shading,
            )?);
        }
        Ok(())
    }

    /// Asks what the camera's view shows at `at`: fractions of the view from its top left
    /// corner, the first [`MAX_PICKS`] of them, read on the next frame drawn. A request not
    /// drawn yet is replaced. Returns false, asking nothing, before
    /// [`MeshletRenderer::enable_picking`].
    ///
    /// What is drawn over the visibility buffer is not seen (decals, glass, holograms,
    /// particles, water): such a pixel names the surface behind.
    pub fn request_picks(&self, at: &[glam::Vec2]) -> bool {
        match &self.picker {
            Some(picker) => {
                picker.request(at);
                true
            }
            None => false,
        }
    }

    /// The answer to the last [`MeshletRenderer::request_picks`], once, in the order asked:
    /// none until the frame that read it is done, two or three frames after the request.
    pub fn take_picks(&self) -> Option<Vec<Picked>> {
        self.picker.as_ref()?.take_done()
    }

    /// Call once per frame, after waiting for `slot` and before [`MeshletRenderer::draw`]:
    /// reads and clears the statistics of the frame that last used `slot` (`None` for the
    /// first frames in flight) and sizes the slot's visible-cluster list. A frame that
    /// dropped clusters raises the size every slot grows to; this slot grows now, the others
    /// when their turn comes, so a jump in demand leaves holes in the frames in flight
    /// until then (two or three).
    pub fn begin_frame(
        &mut self,
        slot: FrameSlot,
        scene: &mut MeshletScene,
    ) -> Result<Option<FrameStats>> {
        // A dynamic scene's edits applied since the last frame, before the streamer plans this
        // frame's pages over the residency they changed (#220).
        scene.begin_scene_frame(slot.frame_number);
        scene.begin_dynamic_frame(slot.frame_number);
        if let Some(picker) = &self.picker {
            picker.begin_frame(slot);
        }
        let streaming = scene.streams_textures();
        let wants = self.texture_feedback.as_ref().and_then(|feedback| {
            feedback.take(
                slot,
                if streaming {
                    None
                } else {
                    scene.textures.as_ref()
                },
            )
        });
        if streaming {
            scene.stream_textures(wants.as_deref(), slot.frame_number)?;
        }
        if let Some(streamer) = scene.streamer.as_mut() {
            streamer.begin_frame(slot.index, slot.frame_number);
        }
        // The work list: the scene's bound up front when small (no frame then ever drops a
        // work item), else grown from the demand the instance cull counts.
        let reserve = scene.work_bound.min(u64::from(WORK_RESERVE_MAX)) as u32;
        if reserve > self.work_target {
            tracing::info!(
                from = self.work_target,
                to = reserve,
                "cull work list reserved"
            );
            self.work_target = reserve;
        }
        let mut raw = [0_u32; STAT_COUNT];
        // Declared `HostRead` by the frame that wrote it (its commands have completed); cleared
        // so that a frame which draws nothing reads as zero.
        self.stats_readback[slot.index].read(0, &mut raw);
        self.stats_readback[slot.index].write(0, &[0_u32; STAT_COUNT]);
        let stats = (slot.frame_number >= FRAMES_IN_FLIGHT as u64).then_some(FrameStats {
            meshlets_pass1: raw[0],
            meshlets_pass2: raw[1],
            triangles: raw[2],
            occluded: raw[3],
            instances_visible: raw[4],
            lod_level_sum: raw[5],
            visible_overflow: raw[6],
            sw_clusters: raw[7],
            sw_triangles: raw[8],
            dense_triangles: raw[9],
            work_items: raw[10],
            work_overflow: raw[11],
            root_entries: raw[12],
            instances_occluded: raw[13],
            cells_listed: raw[14],
            cells_deferred: raw[15],
            cells_opened: raw[16],
            rejected: raw[17],
        });
        if let Some(s) = stats {
            // One capacity for both lists: the larger demand.
            let wanted = s.work_items.max(s.root_entries);
            let target = grown_capacity(self.work_target, u64::from(wanted), WORK_MAX_CAPACITY);
            if target != self.work_target {
                tracing::info!(
                    wanted,
                    from = self.work_target,
                    to = target,
                    "cull work list grown"
                );
                self.work_target = target;
            }
        }
        if let Some(s) = stats {
            let on = software_worth_it(self.sw_auto_on, s.dense_triangles);
            if on != self.sw_auto_on {
                tracing::debug!(
                    dense_triangles = s.dense_triangles,
                    on,
                    "software raster (auto)"
                );
                self.sw_auto_on = on;
            }
        }
        if let Some(s) = stats {
            let on = instance_occlusion_worth_it(
                self.instance_auto_on,
                s.instances_occluded,
                s.instances_visible,
            );
            if on != self.instance_auto_on {
                tracing::debug!(
                    hidden = s.instances_occluded,
                    in_frustum = s.instances_visible,
                    on,
                    "instance occlusion (auto)"
                );
                self.instance_auto_on = on;
            }
        }
        if let Some(s) = stats {
            let wanted = u64::from(s.meshlets_pass1)
                + u64::from(s.meshlets_pass2)
                + u64::from(s.visible_overflow);
            let target = grown_capacity(self.visible_target, wanted, self.visible_max);
            if target != self.visible_target {
                tracing::info!(
                    wanted,
                    from = self.visible_target,
                    to = target,
                    list_mib = %format_args!("{:.1}", f64::from(target) * 8.0 / f64::from(1 << 20)),
                    "visible-cluster list grown"
                );
                self.visible_target = target;
            }
        }
        if let Some(s) = stats {
            let wanted = u64::from(s.rejected);
            let target = grown_capacity(self.rejects_target, wanted, REJECTS_MAX_CAPACITY);
            if target != self.rejects_target {
                tracing::info!(
                    wanted,
                    from = self.rejects_target,
                    to = target,
                    "pass 2 reject list grown"
                );
                self.rejects_target = target;
            }
        }
        Ok(stats)
    }

    /// The frame block of `pass`: `pyramid` is the pyramid this frame's pass 2 tests (built
    /// after pass 1, or the previous one when culling is frozen), `prev` what pass 1 tests.
    fn frame_block(
        &self,
        slot: FrameSlot,
        params: &DrawParams<'_>,
        pass: u32,
        pyramid: usize,
        prev: Option<PrevCull>,
    ) -> GpuFrame {
        let scene = params.scene;
        let hzb = self.hzb[pyramid].extent();
        // Both passes rasterise their dense clusters in software: a cluster is drawn the same
        // way whichever pass draws it, so occlusion changes no pixel (issue #30).
        let mut flags = params.flags;
        flags.0 &= !FLAG_SW_RASTER;
        if self.software_raster(params) {
            flags.0 |= FLAG_SW_RASTER;
        }
        flags.0 &= !FLAG_CUTOUTS;
        if scene.cutout_raster() {
            flags.0 |= FLAG_CUTOUTS;
        }
        flags.0 &= !FLAG_JELLY;
        if scene.jelly {
            flags.0 |= FLAG_JELLY;
        }
        flags.0 &= !FLAG_PREV_PYRAMID;
        if prev.is_some() {
            flags.0 |= FLAG_PREV_PYRAMID;
        }
        flags.0 &= !(FLAG_INSTANCE_OCCLUSION | FLAG_HIDDEN_INSTANCES);
        if self.instance_occlusion(params) {
            flags.0 |= FLAG_INSTANCE_OCCLUSION | FLAG_HIDDEN_INSTANCES;
        } else if params.instance_occlusion == InstanceOcclusion::Auto
            && params.flags.has(CullFlags::OCCLUSION)
            && scene.instance_count >= INSTANCE_OCCLUSION_AUTO_MIN
        {
            flags.0 |= FLAG_HIDDEN_INSTANCES;
        }
        flags.0 &= !FLAG_INSTANCE_CELLS;
        if self.instance_cells(params) {
            flags.0 |= FLAG_INSTANCE_CELLS;
        }
        flags.0 &= !FLAG_STREAMING;
        if scene.streamer.is_some() {
            flags.0 |= FLAG_STREAMING;
        }
        let prev = prev.unwrap_or(PrevCull {
            view: Mat4::IDENTITY,
            camera: params.cull.position,
            p00: 1.0,
            p11: 1.0,
            jitter: Vec2::ZERO,
            pyramid,
        });
        // A point relative to this camera sits `camera − previous camera` further from the
        // previous one (issue #93): a small step, exact in the cells' arithmetic.
        let step = params.cull.position.relative_to(prev.camera);
        let (grass, grass_origin, grass_cell, grass_reach, grass_width, grass_depth, grass_row) =
            self.grass.as_ref().map_or(
                (0, [0.0; 2], 1.0, 0.0, 1, 0, 0),
                crate::grass::Grass::frame_fields,
            );
        let wind = self
            .grass
            .as_ref()
            .map_or(Vec2::ZERO, crate::grass::Grass::wind);
        let way = wind.normalize_or_zero();
        let [grass_now, grass_before] = self.grass_clock.get();
        GpuFrame {
            view_proj: params.view_proj.to_cols_array(),
            cull_view_proj: params.cull.view_proj.to_cols_array(),
            cull_view: params.cull.view.to_cols_array(),
            prev_cull_view: (prev.view * Mat4::from_translation(step)).to_cols_array(),
            planes: frustum_planes(params.cull.view_proj),
            camera_cell: params.cull.position.cell.extend(0).to_array(),
            camera_in_scene: params
                .cull
                .position
                .relative_to(scene.origin)
                .extend(0.0)
                .to_array(),
            camera_local: params.cull.position.local.to_array(),
            instance_count: scene.instance_count,
            work_capacity: self.work_target,
            flags: flags.0,
            pass,
            hzb_image: self.hzb[pyramid].sampled().0,
            hzb_size: [hzb.width, hzb.height],
            p00: params.cull.p00,
            p11: params.cull.p11,
            znear: params.cull.near,
            sun_dir: self.sun_dir.to_array(),
            draw_jitter: params.draw_jitter.to_array(),
            lod_threshold: params.lod_threshold_px,
            viewport_height: params.extent.height as f32,
            pool: scene.pool.address(),
            meshlets: scene.meshlets.address(),
            page_table: scene.page_table.address(),
            meshes: scene.meshes.address(),
            instances: scene.instances.address(),
            stats: self.stats.address(),
            // The work lists, the status words, the visible list and its raster lists and draw
            // commands, the rejects and the deferred instances are transients (#78): their
            // addresses are written at record time ("geometry/cull clears"), 0 here.
            cluster_lookback: 0,
            cluster_groups: cull_groups(self.work_target),
            prev_hzb_image: self.hzb[prev.pyramid].sampled().0,
            work: 0,
            indirect: scene.indirect[slot.index].address(),
            visible: 0,
            visible_capacity: self.visible_target,
            exposure: params.exposure,
            sun_illuminance: self.sun_illuminance,
            ray_glow: self.ray_glow,
            hollow_backs: u32::from(scene.hollow_backs),
            relief_steps: self.relief.step_word(),
            relief_fade: self.relief.fade,
            relief_scale: self.relief.scale,
            micro_ao: self.relief.micro_ao,
            sun_angular_radius: self.sun_angular_radius,
            clusters: scene.clusters[slot.index].address(),
            draws: 0,
            lookback: 0,
            raster: 0,
            target_width: self.extent.width,
            target_height: self.extent.height,
            sw_raster_area: params.sw_raster_area.max(0.0),
            noise_frame: self.noise_frame,
            prev_draw_jitter: prev.jitter.to_array(),
            prev_p00: prev.p00,
            prev_p11: prev.p11,
            roots: 0,
            page_need: scene
                .streamer
                .as_ref()
                .map_or(0, |s| s.need_buffer.address()),
            materials: scene.material_table(slot),
            sun_color: self.sun_color.extend(0.0).to_array(),
            tlas: scene.rays.as_ref().map_or(0, SceneRays::tlas_address),
            rt_scene: scene.rays.as_ref().map_or(0, SceneRays::hit_address),
            deferred: 0,
            cells: scene.cells.address(),
            cell_list: scene.cell_lists[slot.index].address(),
            rejects: 0,
            rejects_capacity: self.rejects_target,
            texture_lod_scale: self.texture_lod_bias.exp2(),
            tlas_movers: scene.rays.as_ref().map_or(0, SceneRays::movers_address),
            skin_clusters: scene.skins.as_ref().map_or(0, SceneSkins::clusters_address),
            skin_vertices: scene.skins.as_ref().map_or(0, SceneSkins::vertices_address),
            skin_joints: scene.skins.as_ref().map_or(0, SceneSkins::joints_address),
            movers_rays: scene.movers_rays(),
            ring_offset: [0.0; 3],
            ring_offset_pad: 0,
            reflection_cubes: self
                .cubes
                .as_ref()
                .filter(|_| self.cubes_live())
                .map_or(0, |c| c.sets[slot.index].address()),
            options: u32::from(self.decal_mirrors && scene.decals_smooth)
                | if self.screen_reflections_on() {
                    OPTION_SCREEN_REFLECTIONS
                } else {
                    0
                }
                | if self.cubes_live() && self.cube_ambient {
                    OPTION_CUBE_AMBIENT
                } else {
                    0
                }
                | if self.screen_gi_on {
                    OPTION_SCREEN_GI
                } else {
                    0
                }
                | if self.height_light_live() {
                    OPTION_HEIGHT_LIGHT
                        | if self.height_settings.cube_colour {
                            OPTION_HEIGHT_COLOUR
                        } else {
                            0
                        }
                        | if self.height_settings.cube_colour && !self.height_settings.cube_tint {
                            OPTION_HEIGHT_OWN_COLOUR
                        } else {
                            0
                        }
                        | if self.height_settings.plants {
                            OPTION_HEIGHT_PLANTS
                        } else {
                            0
                        }
                        | if self.height_settings.street_cubes {
                            OPTION_HEIGHT_STREETS
                        } else {
                            0
                        }
                } else {
                    0
                }
                | if self.fade_rays { OPTION_FADE_RAYS } else { 0 }
                | if self.fuller_cutouts {
                    OPTION_FULLER_CUTOUTS
                } else {
                    0
                }
                | self.relief.option_bits(),
            ground_window: scene.ground_window.get(),
            planet: scene.planet.get().camera,
            planet_axis: scene.planet.get().axis,
            planet_meridian: scene.planet.get().meridian,
            planet_map: scene.planet.get().map,
            lamps: scene.lamp_buffers[slot.index].address(),
            lamp_count: scene.lamp_counts[slot.index].get()[0],
            lamp_list_count: scene.lamp_counts[slot.index].get()[1],
            lamp_lists: scene.lamp_buffers[slot.index].address() + LAMP_LISTS_OFFSET,
            near_lamps: if scene.near_lamps[slot.index].get() {
                scene.lamp_buffers[slot.index].address() + NEAR_LAMPS_OFFSET
            } else {
                0
            },
            decals: scene.decals.as_ref().map_or(0, |d| d.1.address()),
            far_lamps: scene.far_lamps.as_ref().map_or(0, |l| l.record.address()),
            far_shares: scene
                .far_lamps
                .as_ref()
                .map_or(0, |l| l.shares[slot.index].address()),
            ladder: 0,
            fades: scene
                .dynamic
                .as_ref()
                .and_then(|d| d.fades.as_ref())
                .map_or(0, |b| b.address()),
            height_light: {
                // A new frame: the camera's gathered light is declared after this, if at all.
                self.height_light_frame.set(None);
                self.heights
                    .as_ref()
                    .filter(|_| self.height_light_live())
                    .map_or([u32::MAX; 2], |h| h.light.next_indices())
            },
            far_shadows: scene.far_shadows,
            lamp_restir_from: self.lamp_restir_from.unwrap_or(u32::MAX),
            grass,
            grass_origin,
            grass_cell,
            grass_reach,
            grass_width,
            grass_row,
            grass_wind: [way.x, way.y, wind.length(), grass_now],
            grass_wind_before: grass_before,
            grass_depth,
            show_input: self.show_input,
            gi_reference: self.gi_reference,
            ring_mover_first: 0,
            ring_mover_end: 0,
            lamp_atlas: self
                .rings
                .as_ref()
                .filter(|_| self.shadow_rings && self.atlas_on)
                .map_or(0, |g| g.atlas_sets[slot.index].address()),
        }
    }

    /// Declares the passes of this frame's draw: the instance cull, then per mesh pass a
    /// cluster cull (compute, filling the visible-cluster list), the hardware draw of what it
    /// kept and, with the software rasteriser, its raster and merge, with the depth pyramid
    /// built between the two passes when occlusion is on. Everything reads and writes through
    /// declared graph accesses. The draws write the visibility buffer and the depth (both
    /// transients); [`MeshletRenderer::resolve`] shades the result. `extent` must be the
    /// renderer's (see [`MeshletRenderer::resize`]).
    pub fn draw<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        params: DrawParams<'f>,
    ) -> Result<DrawTargets> {
        let occlusion = params.flags.has(CullFlags::OCCLUSION);
        let frozen = params.flags.has(CullFlags::FREEZE);
        let first_pass = if occlusion {
            PASS_PREVIOUSLY_VISIBLE
        } else {
            PASS_SINGLE
        };
        // The pyramids: pass 1 tests the previous frame's, this frame builds the other one
        // after pass 1 for pass 2 (and the next frame's pass 1). A frozen culling camera keeps
        // the last one built, unless there is none yet.
        let prev = self.prev.get().filter(|_| occlusion);
        let build = occlusion && (!frozen || prev.is_none());
        let pyramid = match prev {
            Some(p) if build => 1 - p.pyramid,
            Some(p) => p.pyramid,
            None => 0,
        };
        // The two passes' blocks, written by the first pass's body ("geometry/cull clears")
        // once the transients have their addresses.
        let block1 = self.frame_block(slot, &params, first_pass, pyramid, prev);
        let block2 = self.frame_block(slot, &params, PASS_REMAINDER, pyramid, prev);
        let scene = params.scene;

        let extent = params.extent;
        debug_assert_eq!(
            extent, self.extent,
            "resize the meshlet renderer with the target"
        );
        let depth = graph.transient(TransientDesc {
            name: "depth",
            width: extent.width,
            height: extent.height,
            format: vk::Format::D32_SFLOAT,
            usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            aspect: vk::ImageAspectFlags::DEPTH,
            mip_levels: 1,
        });
        let visibility = graph.transient(TransientDesc {
            name: "visibility",
            width: extent.width,
            height: extent.height,
            format: vk::Format::R32_UINT,
            usage: vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        });
        let software = self.software_raster(&params);
        let hzb = graph.import(&self.hzb[pyramid]);
        let hzb_prev = prev.map(|p| {
            if p.pyramid == pyramid {
                hzb
            } else {
                graph.import(&self.hzb[p.pyramid])
            }
        });
        let io = MeshPassIo {
            visibility,
            depth,
            hzb,
            hzb_prev,
            work: graph.transient_buffer(TransientBufferDesc {
                name: "cull work list",
                size: u64::from(self.work_target) * 8,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            }),
            roots: graph.transient_buffer(TransientBufferDesc {
                name: "cull root list",
                size: u64::from(self.work_target) * 8,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            }),
            cluster_lookback: graph.transient_buffer(TransientBufferDesc {
                name: "cluster cull status words",
                size: cull_lookback_bytes(self.work_target),
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            }),
            indirect: graph.import_buffer(&scene.indirect[slot.index]),
            cell_list: graph.import_buffer(&scene.cell_lists[slot.index]),
            clusters: graph.import_buffer(&scene.clusters[slot.index]),
            lookback: graph.transient_buffer(TransientBufferDesc {
                name: "instance cull status words",
                size: LOOKBACK_RUNS * transient_instances(scene.instance_count).div_ceil(64) * 8,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            }),
            deferred: graph.transient_buffer(TransientBufferDesc {
                name: "deferred instances",
                size: scene.deferred_bytes,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::INDIRECT_BUFFER,
            }),
            // Per instance on a ladder (D-075), its crossing this frame: written by the instance
            // culls, read by the cluster culls and the cut-outs' raster.
            ladder: scene.ladders.then(|| {
                graph.transient_buffer(TransientBufferDesc {
                    name: "ladder crossings",
                    size: 4 * transient_instances(scene.instance_count),
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                })
            }),
            // On the fallback path, one `VkDrawIndexedIndirectCommand` per hardware-drawn
            // cluster of the pass being drawn, the cut-out ones' in a second half (#265).
            draws: (self.path == GeometryPath::IndirectCount).then(|| {
                graph.transient_buffer(TransientBufferDesc {
                    name: "cluster draws",
                    size: 2 * u64::from(self.visible_target) * u64::from(DRAW_COMMAND_BYTES),
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER
                        | vk::BufferUsageFlags::INDIRECT_BUFFER,
                })
            }),
            // `(instance, meshlet | flags)` per listed cluster, pass 1 then pass 2, read by the
            // draws and the resolve.
            visible: graph.transient_buffer(TransientBufferDesc {
                name: "visible clusters",
                size: u64::from(self.visible_target) * 8,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            }),
            // The pass being drawn's raster lists: list slots, hardware-drawn from the front,
            // software-rasterised from the back, and in a second half the cut-out ones (#265).
            raster: graph.transient_buffer(TransientBufferDesc {
                name: "raster lists",
                size: 2 * u64::from(self.visible_target) * 4,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            }),
            // The clusters pass 1 leaves to pass 2 (issue #92): (instance, meshlet | flags)
            // per cluster pass 1 selected and found in view but the previous frame's pyramid
            // hid, in cull order. Pass 2 tests them alone against this frame's pyramid; when
            // they do not all fit, it walks pass 1's work items again, so nothing is lost, and
            // `begin_frame` grows the list from `FrameStats::rejected`.
            rejects: graph.transient_buffer(TransientBufferDesc {
                name: "pass 2 rejects",
                size: u64::from(self.rejects_target) * 8,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            }),
            vis64: self
                .vis64
                .as_ref()
                .filter(|_| software)
                .map(|b| graph.import_buffer(b)),
            stats: graph.import_buffer(&self.stats),
            stats_readback: graph.import_buffer(&self.stats_readback[slot.index]),
            pool: graph.import_buffer(&scene.pool),
            page_table: graph.import_buffer(&scene.page_table),
            need: scene
                .streamer
                .as_ref()
                .map(|s| graph.import_buffer(&s.need_buffer)),
            need_readback: scene
                .streamer
                .as_ref()
                .map(|s| graph.import_buffer(&s.readback[slot.index])),
            instances: (scene.movers.is_some()
                || scene.dynamic.is_some()
                || scene.static_edits.is_some())
            .then(|| graph.import_buffer(&scene.instances)),
            cells: (scene.movers.is_some() || scene.static_edits.is_some())
                .then(|| graph.import_buffer(&scene.cells)),
        };
        let frame_address = self.frame_buffers[slot.index].address();

        // The skinned meshes (#165): their vertices bent by this frame's joints into the pool
        // and the rays' positions, and their structures refitted, before anything reads them;
        // only on a frame that brought joints or heights (#197), the others' still there.
        let mut ray_positions = None;
        let mut skin_blases = Vec::new();
        let mut skins_ran = false;
        if let Some(skins) = scene.skins.as_ref().filter(|s| s.take_fresh()) {
            skins_ran = true;
            let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
            let rays = scene.rays.as_ref().filter(|_| skins.has_rays);
            ray_positions = rays.map(|r| graph.import_buffer(r.hit_positions()));
            let previous = graph.import_buffer(&skins.previous);
            let push = skins.push(
                scene.pool.address(),
                rays.map_or(0, |r| r.hit_positions().address()),
            );
            let pipeline = &self.pipeline_skin;
            let groups = skins.cluster_count;
            graph
                .pass("skin/vertices")
                .buffer(io.pool, BufferAccess::ShaderWrite(compute))
                .buffer(previous, BufferAccess::ShaderWrite(compute))
                .buffer_if(ray_positions, BufferAccess::ShaderWrite(compute))
                .run(move |_, commands| {
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(pipeline, &push);
                    commands.dispatch(groups.min(65_535), groups.div_ceil(65_535), 1);
                    Ok(())
                });
            if let (Some(rays), Some(positions)) = (rays, ray_positions) {
                skin_blases = rays.declare_skin_blas(graph, positions);
            }
        }

        // The movers (#79): this frame's records into the table's last instances, then their
        // cells' bounds and their acceleration structure, before anything reads them.
        let mut movers_tlas = None;
        if let (Some(movers), Some(instances)) = (&scene.movers, io.instances) {
            let ring: &'f Buffer = &movers.ring[movers.current.get()];
            let table: &'f GraphBuffer = &scene.instances;
            let size = std::mem::size_of::<GpuInstance>() as u64;
            let count = movers.len() as u64;
            let at = u64::from(movers.first) * size;
            // Every frame, standing or not: the copy is a microsecond, and the compute queue's
            // probes, which read the table, wait for it. Without it they started at once and ran
            // into the culls, the island's frame 0.07 ms longer for 0.06 ms of passes saved
            // (#198).
            graph
                .pass("movers/upload")
                .buffer(instances, BufferAccess::TransferDst)
                .run(move |_, commands| {
                    commands.copy_buffer_regions(ring, table, &[(0, at, count * size)]);
                    Ok(())
                });
            // Standing as they stood, their skinned meshes unbent (#198): the cells and the
            // structure already hold them; the passes tracing rays read the structure as built.
            let steady = movers.steady.get() > 0 && !skins_ran;
            movers.skipped.set(steady);
            if steady {
                movers_tlas = scene
                    .rays
                    .as_ref()
                    .and_then(|rays| rays.movers_storage(graph));
            }
        }
        if let (Some(movers), Some(instances), Some(cells)) =
            (&scene.movers, io.instances, io.cells)
            && !movers.skipped.get()
        {
            let pipeline = &self.pipeline_cell_bounds;
            let push = CellBoundsPush {
                instances: scene.instances.address(),
                cells: scene.cells.address(),
                count: scene.instance_count,
                first_cell: movers.first / 64,
            };
            let cell_groups = scene.instance_count.div_ceil(64) - movers.first / 64;
            graph
                .pass("movers/cell bounds")
                .buffer(
                    instances,
                    BufferAccess::ShaderRead(vk::PipelineStageFlags2::COMPUTE_SHADER),
                )
                .buffer(
                    cells,
                    BufferAccess::ShaderWrite(vk::PipelineStageFlags2::COMPUTE_SHADER),
                )
                .run(move |_, commands| {
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(pipeline, &push);
                    commands.dispatch(cell_groups, 1, 1);
                    Ok(())
                });
            // Their structure, which the rays trace after the static one.
            movers_tlas = scene.rays.as_ref().and_then(|rays| {
                rays.declare_movers(
                    graph,
                    instances,
                    scene.instances.address(),
                    movers.first,
                    movers.len() as u32,
                    scene.origin,
                    &skin_blases,
                )
            });
        }

        // Static instances changed since the last frame (#323): their records into the table,
        // their cells' bounds, and the static structure updated in place over them. In such a
        // scene the passes tracing rays declare that structure every frame (`MoversFrame`), so a
        // frame's update waits for the frames before it to finish tracing.
        let mut static_tlas = None;
        if let (Some(edits), Some(instances)) = (scene.static_edits.as_ref(), io.instances) {
            match edits.stage(slot.index) {
                Some(staged) => {
                    let staging: &'f Buffer = edits.staging(slot.index);
                    let table: &'f GraphBuffer = &scene.instances;
                    let regions = staged.regions;
                    graph
                        .pass("scene/static edits")
                        .buffer(instances, BufferAccess::TransferDst)
                        .run(move |_, commands| {
                            commands.copy_buffer_regions(staging, table, &regions);
                            Ok(())
                        });
                    if let Some(cells) = io.cells {
                        let pipeline = &self.pipeline_cell_bounds;
                        let push = CellBoundsPush {
                            instances: scene.instances.address(),
                            cells: scene.cells.address(),
                            count: scene.instance_count,
                            first_cell: staged.first / 64,
                        };
                        let cell_groups = staged.last / 64 - staged.first / 64 + 1;
                        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
                        graph
                            .pass("scene/static cell bounds")
                            .buffer(instances, BufferAccess::ShaderRead(compute))
                            .buffer(cells, BufferAccess::ShaderWrite(compute))
                            .run(move |_, commands| {
                                commands.bind_pipeline(pipeline);
                                commands.push_constants(pipeline, &push);
                                commands.dispatch(cell_groups, 1, 1);
                                Ok(())
                            });
                    }
                    static_tlas = scene.rays.as_ref().and_then(|rays| {
                        rays.declare_static_update(
                            graph,
                            instances,
                            scene.instances.address(),
                            staged.first,
                            staged.last,
                            scene.static_count(),
                            scene.origin,
                        )
                    });
                }
                None => {
                    static_tlas = scene
                        .rays
                        .as_ref()
                        .and_then(|rays| rays.static_storage(graph));
                }
            }
        }

        // A dynamic scene's edits published this frame (#220): their pages, page-table entries
        // and instance records, before the streaming's copies (which follow the residency they
        // left) and before anything reads them.
        if let (Some(dynamic), Some(instances)) = (scene.dynamic.as_ref(), io.instances)
            && !dynamic.this_frame.is_empty()
        {
            let edits = &dynamic.this_frame;
            let (pool, table, records): (&'f Buffer, &'f Buffer, &'f Buffer) =
                (&scene.pool, &scene.page_table, &scene.instances);
            graph
                .pass("scene/edit")
                .queue(QueueKind::Transfer)
                .buffer(io.pool, BufferAccess::TransferDst)
                .buffer(io.page_table, BufferAccess::TransferDst)
                .buffer(instances, BufferAccess::TransferDst)
                .run(move |_, commands| {
                    for edit in edits {
                        commands.copy_buffer_regions(&edit.staging, pool, &edit.pool);
                        commands.copy_buffer_regions(&edit.staging, table, &edit.table);
                        commands.copy_buffer_regions(&edit.staging, records, &edit.instances);
                    }
                    Ok(())
                });
        }

        // Streaming: this frame's pages and page-table entries, before anything reads them, on
        // the copy engines (issue #77). Frames with nothing to copy declare nothing.
        if let Some(streamer) = scene.streamer.as_ref()
            && let plan = &streamer.plans[slot.index]
            && !(plan.pages.is_empty() && plan.table.is_empty())
        {
            let staging = streamer.staging(slot.index);
            let (pool, table): (&'f Buffer, &'f Buffer) = (&scene.pool, &scene.page_table);
            graph
                .pass("streaming/upload")
                .queue(QueueKind::Transfer)
                .buffer(io.pool, BufferAccess::TransferDst)
                .buffer(io.page_table, BufferAccess::TransferDst)
                .run(move |_, commands| {
                    commands.copy_buffer_regions(staging, pool, &plan.pages);
                    commands.copy_buffer_regions(staging, table, &plan.table);
                    Ok(())
                });
        }

        // Instance culling and LOD level windows: the work and root lists and the cluster
        // cull's grid. Every cull's status words start cleared.
        let cull_pipeline = &self.pipeline_cull;
        let instance_groups = scene.instance_count.div_ceil(64).max(1);
        let (lookback, cluster_lookback) = (io.lookback, io.cluster_lookback);
        let (work_handle, roots_handle) = (io.work, io.roots);
        let (visible_handle, raster_handle, draws_handle, rejects_handle) =
            (io.visible, io.raster, io.draws, io.rejects);
        let frame_buffer: &'f Buffer = &self.frame_buffers[slot.index];
        let stats: &'f GraphBuffer = &self.stats;
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let need: Option<&'f GraphBuffer> = scene.streamer.as_ref().map(|s| &s.need_buffer);
        let need_bytes = u64::from(scene.page_count.max(1)) * 4;
        // The grids start empty every frame, (x, y, z, count) for the cluster cull and for the
        // draw of each pass, and so do the culls' tickets; the last workgroup of each cull
        // writes the grid it leads to. Reset on the GPU (issue #71): written by the host, they
        // raced the device's writes of two frames before, which nothing made available to it.
        let (indirect, clusters): (&'f GraphBuffer, &'f GraphBuffer) =
            (&scene.indirect[slot.index], &scene.clusters[slot.index]);
        let (deferred_handle, ladder_handle) = (io.deferred, io.ladder);
        let cells = self.instance_cells(&params);
        let cell_list: &'f GraphBuffer = &scene.cell_lists[slot.index];
        let mut clears = graph
            .pass("geometry/cull clears")
            .buffer(io.indirect, BufferAccess::TransferDst)
            .buffer(io.clusters, BufferAccess::TransferDst)
            .buffer(io.lookback, BufferAccess::TransferDst)
            .buffer(io.deferred, BufferAccess::TransferDst)
            .buffer(io.cluster_lookback, BufferAccess::TransferDst)
            .buffer(io.stats, BufferAccess::TransferDst);
        if cells {
            clears = clears.buffer(io.cell_list, BufferAccess::TransferDst);
        }
        if let Some(handle) = io.need {
            clears = clears.buffer(handle, BufferAccess::TransferDst);
        }
        clears.run(move |resources, commands| {
            // The frame's blocks, with the transients' addresses now that they have one (#78:
            // a transient's address holds from its first pass to its last, this frame).
            let (lookback, cluster_lookback) = (
                resources.buffer(lookback),
                resources.buffer(cluster_lookback),
            );
            for (offset, mut block) in [(0, block1), (FRAME_BLOCK_STRIDE, block2)] {
                block.lookback = lookback.address();
                block.cluster_lookback = cluster_lookback.address();
                block.work = resources.buffer(work_handle).address();
                block.roots = resources.buffer(roots_handle).address();
                block.visible = resources.buffer(visible_handle).address();
                block.raster = resources.buffer(raster_handle).address();
                block.draws = draws_handle.map_or(0, |h| resources.buffer(h).address());
                // Without occlusion there is no pass 2, and no list for it.
                block.rejects = resources.buffer_address(rejects_handle);
                block.deferred = resources.buffer(deferred_handle).address();
                block.ladder = ladder_handle.map_or(0, |h| resources.buffer(h).address());
                frame_buffer.write(offset, &[block]);
            }
            commands.update_buffer(indirect, 0, &INDIRECT_START);
            commands.update_buffer(clusters, 0, &CLUSTER_ARGS_START);
            commands.update_buffer(resources.buffer(deferred_handle), 0, &DEFERRED_GRID_START);
            if cells {
                commands.update_buffer(cell_list, 0, &CELL_LIST_START);
            }
            commands.fill_buffer(lookback, 0, lookback.size() & !3, 0);
            commands.fill_buffer(cluster_lookback, 0, cluster_lookback.size() & !3, 0);
            commands.fill_buffer(stats, 0, STATS_BYTES, 0);
            if let Some(need) = need {
                commands.fill_buffer(need, 0, need_bytes, 0);
            }
            Ok(())
        });
        // With cells (issue #38): the cell cull lists the cells in view for instance cull 1,
        // and with instance occlusion defers those the previous pyramid hides whole.
        if cells {
            let pipeline = &self.pipeline_cell_cull;
            let mut builder = graph
                .pass("geometry/cell cull")
                .buffer(io.cell_list, BufferAccess::ShaderReadWrite(compute))
                .buffer(io.lookback, BufferAccess::ShaderReadWrite(compute))
                .buffer(io.stats, BufferAccess::ShaderReadWrite(compute))
                .buffer_if(io.cells, BufferAccess::ShaderRead(compute))
                .buffer_if(io.instances, BufferAccess::ShaderRead(compute));
            if let Some(prev) = io.hzb_prev {
                builder = builder.image(prev, ImageAccess::Sampled(compute));
            }
            builder.run(move |_, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(pipeline, &self.push(frame_address));
                commands.dispatch(scene.instance_count.div_ceil(64).div_ceil(64).max(1), 1, 1);
                Ok(())
            });
        }
        let mut builder = graph
            .pass("geometry/instance cull")
            .buffer(io.work, BufferAccess::ShaderWrite(compute))
            .buffer(io.roots, BufferAccess::ShaderWrite(compute))
            .buffer_if(io.ladder, BufferAccess::ShaderWrite(compute))
            .buffer(io.indirect, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.lookback, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.deferred, BufferAccess::ShaderWrite(compute))
            .buffer(io.stats, BufferAccess::ShaderReadWrite(compute))
            .buffer_if(io.instances, BufferAccess::ShaderRead(compute));
        if cells {
            builder = builder.buffer(
                io.cell_list,
                BufferAccess::IndirectArgsAndShaderRead(compute),
            );
        }
        // Instance occlusion reads the previous pyramid (issue #38).
        if let Some(prev) = io.hzb_prev {
            builder = builder.image(prev, ImageAccess::Sampled(compute));
        }
        builder.run(move |_, commands| {
            commands.bind_pipeline(cull_pipeline);
            commands.push_constants(cull_pipeline, &self.push(frame_address));
            if cells {
                commands.dispatch_indirect(cell_list, 0);
            } else {
                commands.dispatch(instance_groups, 1, 1);
            }
            Ok(())
        });

        let (cull_label, draw_label, raster_label) = if occlusion {
            (
                "geometry/cluster cull 1 (visible last frame)",
                "geometry/meshlet pass 1 (visible last frame)",
                "geometry/software raster 1 (visible last frame)",
            )
        } else {
            (
                "geometry/cluster cull (single pass)",
                "geometry/meshlets (single pass)",
                "geometry/software raster (single pass)",
            )
        };
        let first = MeshPass {
            io,
            frame_address,
            args_offset: 0,
            second: false,
            lists_rejects: occlusion,
        };
        self.cull_pass(graph, cull_label, first, &params, slot);
        if !occlusion {
            self.stats_readback_passes(graph, cull_label, io, slot);
            self.need_readback_passes(graph, cull_label, io, scene, slot);
        }
        self.draw_pass(graph, draw_label, first, &params, slot);
        self.software_passes(graph, raster_label, first, &params, slot);

        if occlusion {
            if build {
                self.pyramid_passes(graph, io, &self.hzb[pyramid]);
            }
            if self.instance_occlusion(&params) {
                self.deferred_cull_pass(
                    graph,
                    io,
                    frame_address + FRAME_BLOCK_STRIDE,
                    slot,
                    scene,
                    cells,
                );
            }
            let second = MeshPass {
                io,
                frame_address: frame_address + FRAME_BLOCK_STRIDE,
                args_offset: CLUSTER_ARGS_PASS_BYTES,
                second: true,
                lists_rejects: false,
            };
            self.cull_pass(
                graph,
                "geometry/cluster cull 2 (occlusion)",
                second,
                &params,
                slot,
            );
            self.stats_readback_passes(graph, "geometry/cluster cull 2 (occlusion)", io, slot);
            self.need_readback_passes(
                graph,
                "geometry/cluster cull 2 (occlusion)",
                io,
                scene,
                slot,
            );
            self.draw_pass(
                graph,
                "geometry/meshlet pass 2 (newly visible)",
                second,
                &params,
                slot,
            );
            self.software_passes(
                graph,
                "geometry/software raster 2 (newly visible)",
                second,
                &params,
                slot,
            );
        }
        let ring_base = self.frame_block(slot, &params, PASS_SINGLE, pyramid, prev);
        // The grass blades (#300) over the clusters both passes drew.
        if let Some(grass) = &self.grass {
            grass.draw(
                graph,
                frame_address,
                params.cull.position.relative_to(scene.origin),
                io.visibility,
                io.depth,
                params.extent,
            );
        }
        let ring_changes = scene.take_ring_changes();
        let mut ring_moved = scene
            .movers
            .as_ref()
            .map_or(Vec::new(), |m| std::mem::take(&mut m.moved.borrow_mut()));
        // A skinned mover that bends where it stands has moved all the same.
        if let (true, Some(movers), Some(skins)) = (skins_ran, &scene.movers, &scene.skins) {
            let bent: HashSet<u32> = skins.meshes.iter().map(|&(mesh, _)| mesh).collect();
            ring_moved.extend(
                movers
                    .last
                    .borrow()
                    .iter()
                    .filter(|record| bent.contains(&record.mesh))
                    .map(record_bounds),
            );
        }
        let (sun_rings, rings) = self
            .shadow_ring_passes(
                graph,
                slot,
                &params,
                io,
                ring_base,
                ring_changes,
                ring_moved,
            )
            .map_or((None, None), |(image, frame)| (image, Some(frame)));
        self.prev.set(match (occlusion, build) {
            (false, _) => None,
            (true, true) => Some(PrevCull {
                view: params.cull.view,
                camera: params.cull.position,
                p00: params.cull.p00,
                p11: params.cull.p11,
                jitter: params.draw_jitter,
                pyramid,
            }),
            (true, false) => prev,
        });
        Ok(DrawTargets {
            depth,
            visibility,
            visible_list: io.visible,
            pages: io.pool,
            page_table: io.page_table,
            movers: match (io.instances, scene.movers.as_ref()) {
                (Some(instances), Some(movers)) => Some(MoversFrame {
                    instances,
                    tlas: movers_tlas,
                    static_tlas,
                    records: scene.instances.address()
                        + u64::from(movers.first) * std::mem::size_of::<GpuInstance>() as u64,
                    previous: movers.ring[movers.previous.get()].address(),
                    count: movers.len() as u32,
                    origin: scene.origin,
                    ray_positions,
                }),
                // A dynamic scene's (#220): the table its edits write, no mover.
                (Some(instances), None) => Some(MoversFrame {
                    instances,
                    tlas: None,
                    static_tlas,
                    records: 0,
                    previous: 0,
                    count: 0,
                    origin: scene.origin,
                    ray_positions,
                }),
                _ => None,
            },
            sun_rings,
            rings,
        })
    }

    /// Whether this frame's smooth rows take their reflections from the screen.
    fn screen_reflections_on(&self) -> bool {
        self.reflections_on_screen && self.screen_reflections.is_some()
    }

    /// Makes what the screen's reflections need (D-108, step 3), and turns them on.
    pub fn enable_screen_reflections(
        &mut self,
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
    ) -> Result<()> {
        self.reflections_on_screen = true;
        if self.screen_reflections.is_some() {
            return Ok(());
        }
        let make = |file: &str, entry: &'static str, bytes: usize, name: &'static str| {
            let module = device
                .create_shader_module(&shaders.compile(file, entry, ShaderStage::Compute)?, name)?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: bytes as u32,
                name,
            });
            device.destroy_shader_module(module);
            pipeline
        };
        let resolve = std::mem::size_of::<ResolvePush>();
        let level = std::mem::size_of::<HzbPush>();
        self.screen_reflections = Some(ScreenReflections {
            reflections: make(
                "meshlet.slang",
                "reflections_screen_main",
                resolve,
                "screen reflections",
            )?,
            depth: make(
                "reflection_pyramid.slang",
                "reflection_depth_main",
                level,
                "reflection depth",
            )?,
            colour: make(
                "reflection_pyramid.slang",
                "reflection_colour_main",
                level,
                "reflection colour",
            )?,
        });
        Ok(())
    }

    /// The two pyramids [`Self::resolve`]'s screen reflections read: the frame's nearest depth and
    /// its colour, as the class passes left them.
    fn reflection_pyramids<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        gpu: &'f ScreenReflections,
        depth: ImageHandle,
        color: ImageHandle,
        extent: vk::Extent2D,
    ) -> [ImageHandle; 2] {
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let levels =
            |limit: u32| (u32::BITS - extent.width.max(extent.height).leading_zeros()).min(limit);
        let size = move |level: u32| {
            (
                (extent.width >> level).max(1),
                (extent.height >> level).max(1),
            )
        };
        let pyramid = |graph: &mut FrameGraph<'f>,
                       name: &'static str,
                       zone: &'static str,
                       format: vk::Format,
                       mips: u32,
                       source: ImageHandle,
                       depth_of_colour: Option<ImageHandle>,
                       pipeline: &'f Pipeline| {
            let image = graph.transient(TransientDesc {
                name,
                width: extent.width,
                height: extent.height,
                format,
                usage: vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE,
                aspect: vk::ImageAspectFlags::COLOR,
                mip_levels: mips,
            });
            for level in 0..mips {
                let (width, height) = size(level);
                let pass = graph.pass(zone);
                let pass = if level == 0 {
                    // The colour's first level reads back what the class passes wrote: behind a
                    // full barrier, as the mirror rays' pass (#349).
                    let pass = if depth_of_colour.is_some() {
                        pass.full_barrier()
                    } else {
                        pass
                    };
                    pass.image(source, ImageAccess::Sampled(compute)).with(
                        |b| match depth_of_colour {
                            Some(depth) => b.image(depth, ImageAccess::Sampled(compute)),
                            None => b,
                        },
                    )
                } else {
                    pass.image_mip(image, level - 1, ImageAccess::Sampled(compute))
                };
                pass.image_mip(image, level, ImageAccess::StorageWrite(compute))
                    .run(move |resources, commands| {
                        let (src_image, src_level, (src_width, src_height)) = if level == 0 {
                            (
                                resources.sampled(source).0,
                                PYRAMID_FROM_THE_FRAME,
                                (width, height),
                            )
                        } else {
                            (resources.sampled(image).0, level - 1, size(level - 1))
                        };
                        commands.bind_pipeline(pipeline);
                        commands.push_constants(
                            pipeline,
                            &HzbPush {
                                src_image,
                                src_level,
                                dst_image: resources.storage(image, level).0,
                                dst_width: width,
                                dst_height: height,
                                pad: [
                                    src_width,
                                    src_height,
                                    depth_of_colour.map_or(0, |d| resources.sampled(d).0),
                                ],
                            },
                        );
                        commands.dispatch(width.div_ceil(8), height.div_ceil(8), 1);
                        Ok(())
                    });
            }
            image
        };
        [
            pyramid(
                graph,
                "reflection depth",
                "shading/reflection depth",
                vk::Format::R32_SFLOAT,
                levels(REFLECTION_DEPTH_LEVELS),
                depth,
                None,
                &gpu.depth,
            ),
            pyramid(
                graph,
                "reflection colour",
                "shading/reflection colour",
                vk::Format::R16G16B16A16_SFLOAT,
                levels(REFLECTION_COLOUR_LEVELS),
                color,
                Some(depth),
                &gpu.colour,
            ),
        ]
    }

    /// Makes what the reflection cubes need and gives them the scene's volumes, in the scene's
    /// frame (D-108, step 3). Their faces are drawn with the shadow rings' chains, so they need
    /// `r.shadows.mode rings`.
    pub fn set_reflection_cubes(
        &mut self,
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        volumes: Vec<crate::reflection_cubes::CubeVolume>,
    ) -> Result<()> {
        use crate::reflection_cubes::{
            CUBE_ATLAS_TEXELS, CUBE_FACE_TEXELS, CUBE_LEVELS, GpuCubeSet,
        };
        self.cube_set.get_mut().set_volumes(volumes);
        if self.cubes.is_some() {
            return Ok(());
        }
        let make = |file: &str, entry: &'static str, bytes: usize, name: &'static str| {
            let module = device
                .create_shader_module(&shaders.compile(file, entry, ShaderStage::Compute)?, name)?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: bytes as u32,
                name,
            });
            device.destroy_shader_module(module);
            pipeline
        };
        let sets = (0..FRAMES_IN_FLIGHT)
            .map(|_| {
                device.create_buffer(BufferDesc {
                    size: std::mem::size_of::<GpuCubeSet>() as u64,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER
                        | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: "reflection cube table",
                })
            })
            .collect::<Result<Vec<_>>>()?;
        self.cubes = Some(ReflectionCubes {
            atlas: GraphImage::new(
                device,
                ImageDesc {
                    width: CUBE_ATLAS_TEXELS,
                    height: CUBE_ATLAS_TEXELS,
                    format: vk::Format::R16G16B16A16_SFLOAT,
                    usage: vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE,
                    aspect: vk::ImageAspectFlags::COLOR,
                    mip_levels: CUBE_LEVELS,
                    name: "reflection cubes",
                },
            )?,
            sets,
            tiles: create_shading_tiles(
                device,
                vk::Extent2D {
                    width: CUBE_FACE_TEXELS,
                    height: CUBE_FACE_TEXELS,
                },
            )?,
            face: make(
                "meshlet.slang",
                "cube_face_main",
                std::mem::size_of::<CubeFacePush>(),
                "reflection cube face",
            )?,
            prefilter: make(
                "reflection_pyramid.slang",
                "cube_prefilter_main",
                std::mem::size_of::<CubePrefilterPush>(),
                "reflection cube prefilter",
            )?,
            diffuse: make(
                "reflection_pyramid.slang",
                "cube_diffuse_main",
                std::mem::size_of::<CubePrefilterPush>(),
                "reflection cube diffuse",
            )?,
        });
        Ok(())
    }

    /// Sets [`Self::cube_portals`]; on a change every cube is drawn again, its light with or
    /// without what its openings let in.
    pub fn set_cube_portals(&mut self, on: bool) {
        if self.cube_portals != on {
            self.cube_portals = on;
            self.cube_set.borrow_mut().invalidate();
        }
    }

    /// Sets [`Self::cube_portals_by_light`]; on a change every cube is drawn again.
    pub fn set_cube_portals_by_light(&mut self, on: bool) {
        if self.cube_portals_by_light != on {
            self.cube_portals_by_light = on;
            self.cube_set.borrow_mut().invalidate();
        }
    }

    /// Sets [`Self::cube_sky_mean`]; on a change every cube is drawn again.
    pub fn set_cube_sky_mean(&mut self, on: bool) {
        if self.cube_sky_mean != on {
            self.cube_sky_mean = on;
            self.cube_set.borrow_mut().invalidate();
        }
    }

    /// The reflection cubes' atlas this frame (D-108), once [`Self::capture_reflection_cubes`] has
    /// run: what a pass that reads the frame record's cubes (`cube_ambient`) declares; None
    /// without cubes.
    pub fn cube_atlas(&self) -> Option<ImageHandle> {
        self.cube_atlas.get()
    }

    /// The cubes' light for a pass of another module this frame, when the shading takes its
    /// ambient light from them (no probes, `cube_ambient`; once [`Self::capture_reflection_cubes`]
    /// has run): see [`CubeLight`].
    pub fn cube_light(&self, slot: FrameSlot) -> Option<CubeLight> {
        let atlas = self.cube_atlas.get()?;
        let cubes = self.cubes.as_ref()?;
        (self.cubes_live() && self.cube_ambient).then(|| CubeLight {
            set: cubes.sets[slot.index].address(),
            atlas,
        })
    }

    /// Whether this frame's misses read the cubes.
    fn cubes_live(&self) -> bool {
        self.cubes_on
            && self.cubes.is_some()
            && self.screen_reflections_on()
            && self.shadow_rings
            && (self.cube_streets || !self.cube_set.borrow().is_empty())
    }

    /// Draws this frame's faces of the reflection cubes (D-108, step 3), before the camera's
    /// resolve. Each face: the rings' chain of culls with a visibility target, the sun's shadow
    /// from the rings, the same resolve as the camera's, then its light into its part of the
    /// cube's octahedral tile. A cube's mips are made when its six faces are new.
    pub fn capture_reflection_cubes<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        scene: &'f MeshletScene,
        targets: DrawTargets,
        ambient: &AmbientLight,
    ) {
        use crate::reflection_cubes::{CUBE_FACE_TEXELS, CUBE_LEVELS, CUBE_TILE_TEXELS};
        self.cube_atlas.set(None);
        if !self.cubes_live() {
            return;
        }
        let changes = std::mem::take(&mut *self.cube_changes.borrow_mut());
        let (Some(cubes), Some(gpu), Some(rings), Some((base, lists)), Some(sky)) = (
            self.cubes.as_ref(),
            self.rings.as_ref(),
            targets.rings,
            self.ring_base.get(),
            ambient.sky,
        ) else {
            return;
        };
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let camera = Vec3::new(
            base.camera_in_scene[0],
            base.camera_in_scene[1],
            base.camera_in_scene[2],
        );
        let sun = Vec3::from_array(base.sun_dir).normalize_or_zero();
        let mut set = self.cube_set.borrow_mut();
        let bounced = self.cube_ambient && ambient.probes.is_none() && self.cube_streets;
        // The sky an opening shows, held to its half-space's mean: for the tier whose rooms the
        // cubes light alone. With rays the diffuse pass is as it was, and reads no sky (#460).
        let sky_mean =
            (self.cube_sky_mean && self.cube_streets).then_some((sky.buffer, sky.address));
        let plan = set.plan(
            camera,
            sun,
            &changes,
            self.cube_budget.min(CUBE_CHAINS as usize),
            bounced,
        );
        let atlas = graph.import(&cubes.atlas);
        self.cube_atlas.set(Some(atlas));
        let mut table = set.table_of(
            cubes.atlas.sampled().0,
            if self.cube_portals_by_light {
                crate::reflection_cubes::CUBE_PORTALS
            } else {
                crate::reflection_cubes::CUBE_STANDING
            },
        );
        if !self.cube_portals {
            table.patches = Zeroable::zeroed();
        }
        cubes.sets[slot.index].write(0, &[table]);
        let table_address = cubes.sets[slot.index].address();
        drop(set);

        let extent = vk::Extent2D {
            width: CUBE_FACE_TEXELS,
            height: CUBE_FACE_TEXELS,
        };
        let face_image = |graph: &mut FrameGraph<'f>,
                          name: &'static str,
                          format: vk::Format,
                          usage: vk::ImageUsageFlags,
                          aspect: vk::ImageAspectFlags| {
            graph.transient(TransientDesc {
                name,
                width: CUBE_FACE_TEXELS,
                height: CUBE_FACE_TEXELS,
                format,
                usage,
                aspect,
                mip_levels: 1,
            })
        };
        use vk::ImageAspectFlags as A;
        use vk::ImageUsageFlags as U;
        let vis = face_image(
            graph,
            "cube visibility",
            vk::Format::R32_UINT,
            U::COLOR_ATTACHMENT | U::SAMPLED,
            A::COLOR,
        );
        let depth = face_image(
            graph,
            "cube depth",
            vk::Format::D32_SFLOAT,
            U::DEPTH_STENCIL_ATTACHMENT | U::SAMPLED,
            A::DEPTH,
        );
        let shadow = face_image(
            graph,
            "cube sun shadow",
            vk::Format::R32_SFLOAT,
            U::STORAGE | U::SAMPLED,
            A::COLOR,
        );
        let colour = face_image(
            graph,
            "cube colour",
            vk::Format::R16G16B16A16_SFLOAT,
            U::STORAGE | U::SAMPLED,
            A::COLOR,
        );
        let io = self.ring_lists_for(
            graph,
            scene,
            lists,
            (base.flags & FLAG_INSTANCE_CELLS) != 0,
            rings.stats,
            targets.pages,
            targets.page_table,
            rings.instances,
            rings.cells,
        );
        // Every frame, however many faces it draws: see `RingIo::transients`.
        let bracket = |graph: &mut FrameGraph<'f>, access: BufferAccess| {
            let mut pass = graph.pass("reflections/cube clears");
            for buffer in io.transients() {
                pass = pass.buffer(buffer, access);
            }
            pass.image(vis, ImageAccess::ColorAttachment)
                .image(depth, ImageAccess::DepthAttachment)
                .image(shadow, ImageAccess::StorageWrite(compute))
                .image(colour, ImageAccess::StorageWrite(compute))
                .run(|_, _| Ok(()));
        };
        bracket(graph, BufferAccess::TransferDst);
        let side = CUBE_FACE_TEXELS as f32;
        let keep = CullFlags::FRUSTUM | CullFlags::LOD | CullFlags::GROUP_WINDOW_OFF;
        // The sky's reflection, which reads the sky alone (dimmed by the cube's light, by a ratio
        // of at most 1): no reflection reads the cubes, so none feeds back round after round.
        // Without it a glass front or a metal came out black in the cubes' reflections. The sun's
        // and the lamps' glints stay out (`sun_light`, `shade_pixel`).
        let shading = CullFlags::SHADOWS
            | CullFlags::SKY_REFLECTIONS
            | CullFlags::SINGLE_SCATTER
            | CullFlags::INDOORS;
        let [work, visible] = lists;
        let face_tiles = [
            graph.import_buffer(&cubes.tiles[0]),
            graph.import_buffer(&cubes.tiles[1]),
        ];
        // What moves is left out: a cube is kept, and what moved on would stay in it.
        let (mover_first, mover_end) = scene
            .movers
            .as_ref()
            .map_or((0, 0), |m| (m.first, m.first + m.len() as u32));
        // With no probes, a face takes the light the heights leave its own texels (D-108 step 6),
        // marched when it is drawn, so that its rounds start from it.
        let face_heights = self
            .heights
            .as_ref()
            .filter(|_| self.height_light_live() && ambient.probes.is_none())
            .zip(rings.heights);
        for (k, draw) in plan.draws.iter().enumerate() {
            let index = RING_CHAINS - CUBE_CHAINS + k as u64;
            let position = scene.origin.offset(draw.center);
            let mut planes = frustum_planes(draw.view_proj);
            planes[5] = [
                -draw.forward.x,
                -draw.forward.y,
                -draw.forward.z,
                draw.reach,
            ];
            let block = GpuFrame {
                view_proj: draw.view_proj.to_cols_array(),
                cull_view_proj: draw.view_proj.to_cols_array(),
                cull_view: draw.view.to_cols_array(),
                planes,
                camera_cell: position.cell.extend(0).to_array(),
                camera_in_scene: [draw.center.x, draw.center.y, draw.center.z, 0.0],
                camera_local: position.local.to_array(),
                flags: (base.flags
                    & (keep | FLAG_STREAMING | FLAG_INSTANCE_CELLS | FLAG_CUTOUTS | shading))
                    | CullFlags::FRUSTUM,
                pass: PASS_SINGLE,
                p00: draw.scale,
                p11: draw.scale,
                viewport_height: side,
                znear: draw.near,
                lod_threshold: CUBE_LOD_ERROR,
                target_width: CUBE_FACE_TEXELS,
                target_height: CUBE_FACE_TEXELS,
                work_capacity: work,
                visible_capacity: visible,
                cluster_groups: cull_groups(work),
                page_need: 0,
                ladder: 0,
                options: OPTION_CUBE_FACE
                    | (base.options & OPTION_CUBE_AMBIENT)
                    | if face_heights.is_some() {
                        // Its colour as the camera's view has it (#480): a face that still
                        // took the street cubes' was the colour of where the camera had been.
                        base.options
                            & (OPTION_HEIGHT_LIGHT
                                | OPTION_HEIGHT_STREETS
                                | OPTION_HEIGHT_COLOUR
                                | OPTION_HEIGHT_OWN_COLOUR)
                    } else {
                        0
                    },
                height_light: face_heights.map_or([u32::MAX; 2], |(h, _)| h.light.face_indices()),
                sw_raster_area: 0.0,
                ring_mover_first: mover_first,
                ring_mover_end: mover_end,
                tlas: 0,
                rt_scene: 0,
                tlas_movers: 0,
                movers_rays: 0,
                ring_offset: (draw.center - camera).to_array(),
                ..base
            };
            let rect = vk::Rect2D {
                offset: vk::Offset2D::default(),
                extent,
            };
            self.ring_chain(
                graph,
                gpu,
                slot,
                scene,
                io,
                RingChain {
                    block,
                    index,
                    target: depth,
                    rect,
                    clear: true,
                    area: CUBE_FACE_TEXELS,
                    capture: Some(vis),
                },
            );
            let frame = gpu.blocks[slot.index].address() + index * FRAME_BLOCK_STRIDE;
            // The sun's shadow, as for the camera without a denoiser.
            let pipeline = &gpu.sample;
            let set = rings.set;
            let mut builder = graph
                .pass("reflections/cube shadow")
                .image(vis, ImageAccess::Sampled(compute))
                .image(depth, ImageAccess::Sampled(compute))
                .image(shadow, ImageAccess::StorageWrite(compute))
                .buffer(io.visible, BufferAccess::ShaderRead(compute))
                .buffer(io.pool, BufferAccess::ShaderRead(compute))
                .buffer(io.page_table, BufferAccess::ShaderRead(compute))
                .buffer_if(io.instances, BufferAccess::ShaderRead(compute));
            for image in rings.composed {
                builder = builder.image(image, ImageAccess::Sampled(compute));
            }
            builder.run(move |resources, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(
                    pipeline,
                    &RingPush {
                        frame,
                        set,
                        vis_image: resources.sampled(vis).0,
                        out_image: resources.storage(shadow, 0).0,
                        width: CUBE_FACE_TEXELS,
                        height: CUBE_FACE_TEXELS,
                        depth_image: resources.sampled(depth).0,
                        pad: [0; 3],
                    },
                );
                commands.dispatch(
                    CUBE_FACE_TEXELS.div_ceil(8),
                    CUBE_FACE_TEXELS.div_ceil(8),
                    1,
                );
                Ok(())
            });
            let height_light = face_heights.map(|(h, heights)| {
                h.light.draw_face(
                    graph,
                    slot,
                    k,
                    depth,
                    draw.view_proj,
                    crate::height_light::HeightLightScene {
                        heights,
                        rings: Some(rings.sun()),
                        sky,
                        sun_dir: self.sun_dir,
                        sun_color: self.sun_color,
                        offset: draw.center - camera,
                        clouds: ambient.clouds,
                        camera,
                        // A cube's face gives the heights' light its colour, not its amount.
                        lamps: None,
                        lamp_units: 0.0,
                    },
                    self.height_settings,
                )
            });
            self.resolve_view(
                graph,
                slot,
                ResolveView {
                    frame,
                    tiles: &cubes.tiles,
                    camera: false,
                    imported: Some(face_tiles),
                    atlas: rings.atlas,
                    cube_light: Some(atlas),
                    height_light,
                },
                DrawTargets {
                    depth,
                    visibility: vis,
                    visible_list: io.visible,
                    pages: targets.pages,
                    page_table: targets.page_table,
                    movers: targets.movers,
                    sun_rings: None,
                    rings: None,
                },
                colour,
                extent,
                Some([0.0, 0.0, 0.0, 0.0]),
                AmbientLight {
                    sky: ambient.sky,
                    occlusion: None,
                    probes: ambient.probes,
                    wet_ground: None,
                    movers: targets.movers,
                    clouds: ambient.clouds,
                    sun_shadow: Some(shadow),
                    diffuse_bounce: None,
                    reflection_history: None,
                    lamp_shadows: LampShadows::default(),
                },
            );
            let pipeline = &cubes.face;
            let (face, tile) = (draw.face, draw.tile);
            let sky_address = sky.address;
            // It reads back the colour the class passes wrote: behind a full barrier (#349's
            // kind; without it, whole tiles of a face's layered ground held the memory as before).
            graph
                .pass("reflections/cube face")
                .full_barrier()
                .image(colour, ImageAccess::Sampled(compute))
                .image(vis, ImageAccess::Sampled(compute))
                .image_mip(atlas, 0, ImageAccess::StorageWrite(compute))
                .buffer(sky.buffer, BufferAccess::ShaderRead(compute))
                .image(sky.table, ImageAccess::Sampled(compute))
                .run(move |resources, commands| {
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(
                        pipeline,
                        &CubeFacePush {
                            frame,
                            sky: sky_address,
                            colour_image: resources.sampled(colour).0,
                            vis_image: resources.sampled(vis).0,
                            atlas_image: resources.storage(atlas, 0).0,
                            face,
                            tile,
                            pad: [0; 2],
                        },
                    );
                    commands.dispatch(
                        CUBE_TILE_TEXELS.div_ceil(8),
                        CUBE_TILE_TEXELS.div_ceil(8),
                        1,
                    );
                    Ok(())
                });
        }
        bracket(graph, BufferAccess::TransferSrc);
        for finished in plan.finished {
            let tile = finished.tile;
            for level in 1..CUBE_LEVELS {
                let side = CUBE_TILE_TEXELS >> level;
                // The last level is the diffuse light: one workgroup holds its tile, which reads
                // what the level held (the light the round's faces were drawn under) to settle it.
                let last = level + 1 == CUBE_LEVELS;
                let (pipeline, write) = if last {
                    (&cubes.diffuse, ImageAccess::StorageReadWrite(compute))
                } else {
                    (&cubes.prefilter, ImageAccess::StorageWrite(compute))
                };
                graph
                    .pass(if last {
                        "reflections/cube diffuse"
                    } else {
                        "reflections/cube prefilter"
                    })
                    .image_mip(atlas, 0, ImageAccess::Sampled(compute))
                    .image_mip(atlas, level, write)
                    .buffer_if(
                        sky_mean.filter(|_| last).map(|(buffer, _)| buffer),
                        BufferAccess::ShaderRead(compute),
                    )
                    .run(move |resources, commands| {
                        commands.bind_pipeline(pipeline);
                        commands.push_constants(
                            pipeline,
                            &CubePrefilterPush {
                                src_image: resources.sampled(atlas).0,
                                dst_image: resources.storage(atlas, level).0,
                                level,
                                side,
                                tile,
                                round: finished.round as u32,
                                pad: 0,
                                cubes: table_address,
                                sky: sky_mean.filter(|_| last).map_or(0, |(_, address)| address),
                            },
                        );
                        commands.dispatch(side.div_ceil(8), side.div_ceil(8), 1);
                        Ok(())
                    });
            }
        }
    }

    /// Makes the shadow rings' images and pipelines (D-108) if they are not there, and turns the
    /// rings on: about 160 MB. Not made in a scene that has no use for them.
    pub fn enable_shadow_rings(
        &mut self,
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
    ) -> Result<()> {
        use crate::shadow_rings::{RING_COUNT, RING_TEXELS};
        self.shadow_rings = true;
        // What changed while they were off was not kept.
        self.ring_cache.get_mut().clear();
        self.height_cache.get_mut().clear();
        self.crown_cache.get_mut().clear();
        self.underside_cache.get_mut().clear();
        self.lamp_atlas.get_mut().clear();
        if let Some(heights) = &self.heights {
            heights.light.invalidate();
        }
        if self.rings.is_some() {
            return Ok(());
        }
        let layers = |name: &str| -> Result<Vec<GraphImage>> {
            (0..RING_COUNT)
                .map(|i| {
                    GraphImage::new(
                        device,
                        ImageDesc {
                            width: RING_TEXELS,
                            height: RING_TEXELS,
                            format: vk::Format::D32_SFLOAT,
                            usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
                                | vk::ImageUsageFlags::SAMPLED
                                | vk::ImageUsageFlags::TRANSFER_SRC
                                | vk::ImageUsageFlags::TRANSFER_DST,
                            aspect: vk::ImageAspectFlags::DEPTH,
                            mip_levels: 1,
                            name: &format!("shadow ring {name} {i}"),
                        },
                    )
                })
                .collect()
        };
        let host = |size: u64, name: &str| -> Result<Vec<Buffer>> {
            (0..FRAMES_IN_FLIGHT)
                .map(|i| {
                    device.create_buffer(BufferDesc {
                        size,
                        usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                        location: MemoryLocation::CpuToGpu,
                        category: MemoryCategory::Frame,
                        name: &format!("{name} {i}"),
                    })
                })
                .collect()
        };
        let (stage, solid_geometry, cutout_geometry, cutout_fragment) = match self.path {
            GeometryPath::MeshShader => (
                ShaderStage::Mesh,
                "ring_mesh_main",
                "mesh_cutout_main",
                "frag_ring_cutout_main",
            ),
            GeometryPath::IndirectCount => (
                ShaderStage::Vertex,
                "ring_vertex_main",
                "vertex_cutout_main",
                "frag_ring_fallback_cutout_main",
            ),
        };
        let module = |entry: &str, stage: ShaderStage| {
            device.create_shader_module(&shaders.compile("meshlet.slang", entry, stage)?, entry)
        };
        let geometry = module(solid_geometry, stage)?;
        let fragment = module("frag_ring_main", ShaderStage::Fragment)?;
        let cut_geometry = module(cutout_geometry, stage)?;
        let cut_fragment = module(cutout_fragment, ShaderStage::Fragment)?;
        let sample = module("sun_shadow_ring_main", ShaderStage::Compute)?;
        let trace = module("sun_shadow_ring_trace_main", ShaderStage::Compute)?;
        let path = self.path;
        let depth_only = |g: (vk::ShaderModule, &str), f: (vk::ShaderModule, &str), name: &str| {
            let push_constant_bytes = std::mem::size_of::<Push>() as u32;
            // No face culled: the worlds' shells are open, and a shell's far side casts too.
            match path {
                GeometryPath::MeshShader => device.create_mesh_pipeline(&MeshPipelineDesc {
                    task: None,
                    mesh: g,
                    fragment: f,
                    color_formats: &[],
                    depth_format: Some(vk::Format::D32_SFLOAT),
                    push_constant_bytes,
                    cull_mode: vk::CullModeFlags::NONE,
                    wireframe: false,
                    depth_test: true,
                    name,
                }),
                GeometryPath::IndirectCount => device.create_vertex_pipeline(&VertexPipelineDesc {
                    vertex: g,
                    fragment: f,
                    color_formats: &[],
                    depth_format: Some(vk::Format::D32_SFLOAT),
                    push_constant_bytes,
                    cull_mode: vk::CullModeFlags::NONE,
                    wireframe: false,
                    depth_test: true,
                    alpha_blend: false,
                    premultiplied: false,
                    name,
                }),
            }
        };
        let solid = depth_only(
            (geometry, solid_geometry),
            (fragment, "frag_ring_main"),
            "shadow ring",
        )?;
        let cutouts = depth_only(
            (cut_geometry, cutout_geometry),
            (cut_fragment, cutout_fragment),
            "shadow ring cut-outs",
        )?;
        let sample_pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (sample, "sun_shadow_ring_main"),
            push_constant_bytes: std::mem::size_of::<RingPush>() as u32,
            name: "shadow rings' shading",
        })?;
        let lamp_pass = |entry: &'static str, name: &'static str| -> Result<Pipeline> {
            let module = device.create_shader_module(
                &shaders.compile("meshlet.slang", entry, ShaderStage::Compute)?,
                name,
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: std::mem::size_of::<LampShadowPush>() as u32,
                name,
            });
            device.destroy_shader_module(module);
            pipeline
        };
        let lamp_passes = [
            lamp_pass("lamp_rays_atlas_main", "lamp atlas samples")?,
            lamp_pass("lamp_filter_main", "lamp shadow filter (atlas)")?,
            lamp_pass("lamp_spread_main", "lamp shadow spread (atlas)")?,
        ];
        let atlas_layer = |name: &str| {
            GraphImage::new(
                device,
                ImageDesc {
                    width: crate::shadow_atlas::ATLAS_TEXELS,
                    height: crate::shadow_atlas::ATLAS_TEXELS,
                    format: vk::Format::D32_SFLOAT,
                    usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_SRC
                        | vk::ImageUsageFlags::TRANSFER_DST,
                    aspect: vk::ImageAspectFlags::DEPTH,
                    mip_levels: 1,
                    name,
                },
            )
        };
        let trace_pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (trace, "sun_shadow_ring_trace_main"),
            push_constant_bytes: std::mem::size_of::<RingTracePush>() as u32,
            name: "shadow rings' sun samples",
        })?;
        for m in [
            geometry,
            fragment,
            cut_geometry,
            cut_fragment,
            sample,
            trace,
        ] {
            device.destroy_shader_module(m);
        }
        self.rings = Some(ShadowRingsGpu {
            statics: layers("static")?,
            composed: layers("composed")?,
            blocks: host(RING_CHAINS * FRAME_BLOCK_STRIDE, "shadow ring blocks")?,
            sets: host(
                std::mem::size_of::<crate::shadow_rings::GpuRingSet>() as u64,
                "shadow ring set",
            )?,
            stats: (0..FRAMES_IN_FLIGHT)
                .map(|i| {
                    device
                        .create_buffer(BufferDesc {
                            size: RING_CHAINS * STATS_BYTES,
                            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                            location: MemoryLocation::GpuToCpu,
                            category: MemoryCategory::Frame,
                            name: &format!("shadow ring counters {i}"),
                        })
                        .map(GraphBuffer::new)
                })
                .collect::<Result<Vec<_>>>()?,
            solid,
            cutouts,
            sample: sample_pipeline,
            trace: trace_pipeline,
            atlas_static: atlas_layer("lamp atlas static")?,
            atlas_composed: atlas_layer("lamp atlas composed")?,
            atlas_sets: host(crate::shadow_atlas::ATLAS_SET_BYTES, "lamp atlas table")?,
            lamp_passes,
        });
        tracing::info!("the sun's shadow rings are made (D-108)");
        Ok(())
    }

    /// Has the rings drawn again from nothing: what they hold no longer holds (`r.shadows.lod`).
    pub fn invalidate_shadow_rings(&mut self) {
        self.ring_cache.get_mut().clear();
        self.height_cache.get_mut().clear();
        self.crown_cache.get_mut().clear();
        self.underside_cache.get_mut().clear();
        self.lamp_atlas.get_mut().clear();
    }

    /// Makes the heights seen from above and the passes that gather the light against them
    /// (D-108 step 6) for a frame of `extent`, if they are not there: two levels of 2048 × 2048
    /// `D32_SFLOAT` and the plants' tops' one (#418), about 48 MB. [`Self::height_light_on`]
    /// turns them on, with the shadow rings, whose chains draw them.
    pub fn enable_height_light(
        &mut self,
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        extent: vk::Extent2D,
    ) -> Result<()> {
        use crate::shadow_rings::{GpuHeightSet, HEIGHT_LEVELS, RING_TEXELS};
        if self
            .heights
            .as_ref()
            .is_some_and(|h| h.light.extent() == extent)
        {
            return Ok(());
        }
        let levels = (0..HEIGHT_LEVELS)
            .map(|i| {
                GraphImage::new(
                    device,
                    ImageDesc {
                        width: RING_TEXELS,
                        height: RING_TEXELS,
                        format: vk::Format::D32_SFLOAT,
                        usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
                            | vk::ImageUsageFlags::SAMPLED,
                        aspect: vk::ImageAspectFlags::DEPTH,
                        mip_levels: 1,
                        name: &format!("heights from above {i}"),
                    },
                )
            })
            .collect::<Result<Vec<_>>>()?;
        let crowns = GraphImage::new(
            device,
            ImageDesc {
                width: RING_TEXELS,
                height: RING_TEXELS,
                format: vk::Format::D32_SFLOAT,
                usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                aspect: vk::ImageAspectFlags::DEPTH,
                mip_levels: 1,
                name: "plants' tops from above",
            },
        )?;
        let undersides = GraphImage::new(
            device,
            ImageDesc {
                width: RING_TEXELS,
                height: RING_TEXELS,
                format: vk::Format::D32_SFLOAT,
                usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                aspect: vk::ImageAspectFlags::DEPTH,
                mip_levels: 1,
                name: "plants' undersides from below",
            },
        )?;
        let closed = GraphImage::new(
            device,
            ImageDesc {
                width: RING_TEXELS,
                height: RING_TEXELS,
                format: vk::Format::R16G16_SFLOAT,
                usage: vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE,
                aspect: vk::ImageAspectFlags::COLOR,
                mip_levels: 1,
                name: "plants' crowns closed",
            },
        )?;
        let tops = GraphBuffer::new(device.create_buffer(BufferDesc {
            size: (crate::shadow_rings::HEIGHT_TOPS_FLOATS * 4) as u64,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            location: MemoryLocation::CpuToGpu,
            category: MemoryCategory::Frame,
            name: "heights' tiles' tops",
        })?);
        // A tile not drawn yet holds nothing: the lowest there is.
        tops.write(0, &[0.0_f32; crate::shadow_rings::HEIGHT_TOPS_FLOATS]);
        let pyramid = |format: vk::Format, name: &'static str| {
            GraphImage::new(
                device,
                ImageDesc {
                    width: RING_TEXELS / 2,
                    height: RING_TEXELS / 2,
                    format,
                    usage: vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE,
                    aspect: vk::ImageAspectFlags::COLOR,
                    mip_levels: crate::shadow_rings::PYRAMID_MIPS,
                    name,
                },
            )
        };
        let pyramids = [
            pyramid(vk::Format::R32_SFLOAT, "heights' pyramid, fine")?,
            pyramid(vk::Format::R32_SFLOAT, "heights' pyramid, wide")?,
        ];
        let closed_pyramid = pyramid(vk::Format::R16G16_SFLOAT, "plants' crowns' pyramid")?;
        let sets = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                device.create_buffer(BufferDesc {
                    size: std::mem::size_of::<GpuHeightSet>() as u64,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("heights from above, set {i}"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let light = crate::height_light::HeightLight::new(
            device,
            shaders,
            extent,
            crate::reflection_cubes::CUBE_FACE_TEXELS,
        )?;
        self.heights = Some(HeightsGpu {
            levels,
            crowns,
            undersides,
            closed,
            closed_floor: Cell::new(f64::NAN),
            close_all: Cell::new(true),
            tops,
            pyramids,
            closed_pyramid,
            pyramids_made: Cell::new(false),
            sets,
            light,
        });
        // New images hold nothing.
        self.height_cache.get_mut().clear();
        self.crown_cache.get_mut().clear();
        self.underside_cache.get_mut().clear();
        tracing::info!("the heights seen from above are made (D-108 step 6)");
        Ok(())
    }

    /// Lets the heights and their passes go: the frame's size changed, and
    /// [`Self::enable_height_light`] makes them again.
    pub fn release_height_light(&mut self) {
        self.heights = None;
        self.height_light_frame.set(None);
    }

    /// Whether this frame's shading takes the open sky's light as the heights leave it.
    fn height_light_live(&self) -> bool {
        self.height_light_on && self.heights.is_some() && self.shadow_rings && self.rings.is_some()
    }

    /// Declares the passes that gather, for the camera's view, the light the heights seen from
    /// above leave each surface (D-108 step 6), before [`Self::resolve`], which then reads it in
    /// the open sky's place. Nothing where it is off, under probes or without a sky.
    pub fn gather_height_light<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        targets: DrawTargets,
        ambient: &AmbientLight,
        view: crate::height_light::HeightLightView,
    ) {
        let Some(gpu) = self.heights.as_ref().filter(|_| self.height_light_live()) else {
            return;
        };
        let (Some(rings), Some(sky), None) = (targets.rings, ambient.sky, ambient.probes) else {
            return;
        };
        let Some(heights) = rings.heights else {
            return;
        };
        let scene = crate::height_light::HeightLightScene {
            heights,
            rings: Some(rings.sun()),
            sky,
            sun_dir: self.sun_dir,
            sun_color: self.sun_color,
            offset: Vec3::ZERO,
            clouds: ambient.clouds,
            camera: view.camera,
            lamps: view.lamps.filter(|_| self.height_settings.lamps),
            lamp_units: 1.0 / self.sun_illuminance.max(1e-9),
        };
        self.height_light_frame.set(Some(gpu.light.draw(
            graph,
            slot,
            self.ring_frame.get(),
            targets.depth,
            view,
            scene,
            self.height_settings,
        )));
    }

    /// Declares the pass that gathers, for each pane of a glass, the light the heights seen from
    /// above leave its outer face (#465), where [`Self::gather_height_light`] gathers the
    /// camera's view's: the glass pass then lights a pane's cloths as the wall round it
    /// ([`crate::GlassParams::pane_light`]). `None` where the heights' light is off, under
    /// probes, without a sky, or with `r.gi.heights_panes` off.
    pub fn gather_pane_light<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        targets: DrawTargets,
        ambient: &AmbientLight,
        view: crate::height_light::HeightLightView,
        panes: crate::height_light::PaneLightSource<'f>,
    ) -> Option<forge_gpu::BufferHandle> {
        let gpu = self
            .heights
            .as_ref()
            .filter(|_| self.height_light_live() && self.height_settings.panes)?;
        let (Some(rings), Some(sky), None) = (targets.rings, ambient.sky, ambient.probes) else {
            return None;
        };
        let heights = rings.heights?;
        let scene = crate::height_light::HeightLightScene {
            heights,
            rings: Some(rings.sun()),
            sky,
            sun_dir: self.sun_dir,
            sun_color: self.sun_color,
            offset: Vec3::ZERO,
            clouds: ambient.clouds,
            camera: view.camera,
            lamps: view.lamps.filter(|_| self.height_settings.lamps),
            lamp_units: 1.0 / self.sun_illuminance.max(1e-9),
        };
        Some(
            gpu.light
                .panes(graph, slot, view.frame, &scene, self.height_settings, panes),
        )
    }

    /// Tells the rings that what stands within `radius` metres of `center` (the coordinates of
    /// [`forge_world::CellPos::to_f64`]) has changed: its tiles are drawn again.
    pub fn shadow_rings_changed(&self, center: DVec3, radius: f64) {
        if self.shadow_rings {
            self.ring_changes.borrow_mut().push((center, radius));
        }
    }

    /// Draws what the shadow rings need this frame (D-108) and shades the frame's pixels from
    /// them. `None` with the rings off.
    #[allow(clippy::too_many_arguments)]
    fn shadow_ring_passes<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        params: &DrawParams<'f>,
        io: MeshPassIo,
        base: GpuFrame,
        changes: Vec<(DVec3, f64)>,
        moved: Vec<(DVec3, f64)>,
    ) -> Option<(Option<ImageHandle>, RingFrame)> {
        use crate::shadow_rings::{GpuRingSet, RING_COUNT, RING_TEXELS, RingMovers, TILE_TEXELS};
        let gpu = self.rings.as_ref().filter(|_| self.shadow_rings)?;
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let scene = params.scene;
        let camera = params.cull.position.to_f64();
        let movers = match scene.movers.as_ref().filter(|m| m.len() > 0) {
            None => RingMovers::None,
            Some(m) if m.skipped.get() => RingMovers::Standing,
            Some(_) => RingMovers::Moving,
        };
        let frame = self.ring_frame.get();
        self.ring_frame.set(frame + 1);
        let mut cache = self.ring_cache.borrow_mut();
        // What this slot's last frame could not fit (its fence has passed): longer lists, and
        // every tile again, as a tile drawn short is not known to be.
        let counters: &'f GraphBuffer = &gpu.stats[slot.index];
        let mut counted = vec![0_u32; (RING_CHAINS * STATS_BYTES / 4) as usize];
        counters.read(0, &mut counted);
        counters.write(0, &vec![0_u32; counted.len()]);
        let short_by = counted.chunks(STAT_COUNT).fold([0_u32; 2], |sum, c| {
            [
                sum[0].max(c[RING_STAT_WORK_OVERFLOW]),
                sum[1].max(c[RING_STAT_VISIBLE_OVERFLOW]),
            ]
        });
        let [work, visible] = self.ring_lists.get();
        let (work, visible) = (work.max(self.work_target), visible.max(self.visible_target));
        let grown = (
            if short_by[0] > 0 {
                (work * 2).max(work + short_by[0]).min(WORK_MAX_CAPACITY)
            } else {
                work
            },
            if short_by[1] > 0 {
                (visible * 2)
                    .max(visible + short_by[1])
                    .min(self.visible_max)
            } else {
                visible
            },
        );
        let (work, visible) = if grown != (work, visible) {
            tracing::warn!(
                work = grown.0,
                visible = grown.1,
                short_work = short_by[0],
                short_visible = short_by[1],
                "a shadow ring's lists were too short: longer, and the rings drawn again"
            );
            self.ring_lists.set([grown.0, grown.1]);
            cache.clear();
            self.height_cache.borrow_mut().clear();
            self.crown_cache.borrow_mut().clear();
            self.underside_cache.borrow_mut().clear();
            self.lamp_atlas.borrow_mut().redraw_all();
            grown
        } else {
            (work, visible)
        };
        let atlas_changes: Vec<_> = self
            .ring_changes
            .borrow_mut()
            .drain(..)
            .chain(changes)
            .collect();
        for &(center, radius) in &atlas_changes {
            cache.mark_changed(center, radius);
        }
        // Cluster pages that come in name no tile: the tiles are gone round for a while after.
        if scene
            .streamer
            .as_ref()
            .is_some_and(|s| !s.plans[slot.index].pages.is_empty())
        {
            self.ring_refresh.set(RING_REFRESH_FRAMES);
        }
        let refresh = self.ring_refresh.get() > 0;
        self.ring_refresh
            .set(self.ring_refresh.get().saturating_sub(1));
        let plan = cache.plan(
            camera,
            self.sun_dir.as_dvec3(),
            self.ring_budget,
            movers,
            &moved,
            frame,
            refresh,
        );
        let statics: Vec<ImageHandle> = gpu.statics.iter().map(|i| graph.import(i)).collect();
        let composed: Vec<ImageHandle> = gpu.composed.iter().map(|i| graph.import(i)).collect();

        let keep = CullFlags::FRUSTUM | CullFlags::LOD | CullFlags::GROUP_WINDOW_OFF;
        let block_for = |r: &crate::shadow_rings::Ring,
                         far: bool,
                         tile: [i64; 2],
                         tiles: [u32; 2],
                         layer: u32| {
            let layer = layer | if far { OPTION_RING_FAR } else { 0 };
            let view = r.clip_from_relative(camera, tile, tiles);
            let (first, end) = scene
                .movers
                .as_ref()
                .map_or((0, 0), |m| (m.first, m.first + m.len() as u32));
            GpuFrame {
                view_proj: view.to_cols_array(),
                cull_view_proj: view.to_cols_array(),
                cull_view: Mat4::IDENTITY.to_cols_array(),
                planes: r.planes(camera, tile, tiles),
                flags: (base.flags & (keep | FLAG_STREAMING | FLAG_INSTANCE_CELLS | FLAG_CUTOUTS))
                    | CullFlags::FRUSTUM,
                pass: PASS_SINGLE,
                p00: 1.0,
                p11: (1.0 / r.texel()) as f32,
                viewport_height: 2.0,
                znear: 1e-3,
                lod_threshold: self.ring_lod,
                target_width: RING_TEXELS,
                target_height: RING_TEXELS,
                work_capacity: work,
                visible_capacity: visible,
                cluster_groups: cull_groups(work),
                page_need: 0,
                ladder: 0,
                options: OPTION_RING | OPTION_RING_ORTHO | layer,
                ring_mover_first: first,
                ring_mover_end: end,
                ..base
            }
        };
        let block_of = |ring: usize, tile: [i64; 2], tiles: [u32; 2], layer: u32| {
            let far = scene.far_shadows > 0.0
                && ring > 0
                && cache.ring(ring - 1).width() * 0.5 >= f64::from(scene.far_shadows);
            block_for(cache.ring(ring), far, tile, tiles, layer)
        };
        let texels = |slots: u32| slots * TILE_TEXELS;
        let extent_height = params.extent.height as f32;
        let cells = (base.flags & FLAG_INSTANCE_CELLS) != 0;
        let stats = graph.import_buffer(counters);
        let ring_io = self.ring_lists_for(
            graph,
            scene,
            [work, visible],
            cells,
            stats,
            io.pool,
            io.page_table,
            io.instances,
            io.cells,
        );
        self.ring_base.set(Some((base, [work, visible])));
        if self.cubes_live() {
            let origin = scene.origin.to_f64();
            self.cube_changes.borrow_mut().extend(
                atlas_changes
                    .iter()
                    .map(|(c, r)| ((*c - origin).as_vec3(), *r as f32)),
            );
        }
        // Every frame, however many draws it makes: see `RingIo::transients`.
        let mut opening = graph.pass("shadow/ring clears");
        for buffer in ring_io.transients() {
            opening = opening.buffer(buffer, BufferAccess::TransferDst);
        }
        opening.run(|_, _| Ok(()));
        let index = Cell::new(0u64);
        let chains_for_shadows = RING_CHAINS - if self.cubes_live() { CUBE_CHAINS } else { 0 };
        let chain = |graph: &mut FrameGraph<'f>, block, target, rect, clear, area| {
            let at = index.get();
            if at < chains_for_shadows {
                self.ring_chain(
                    graph,
                    gpu,
                    slot,
                    scene,
                    ring_io,
                    RingChain {
                        block,
                        index: at,
                        target,
                        rect,
                        clear,
                        area,
                        capture: None,
                    },
                );
                index.set(at + 1);
            }
        };
        for draw in &plan.draws {
            let tiles = [draw.rect.w, draw.rect.h];
            let rect = vk::Rect2D {
                offset: vk::Offset2D {
                    x: texels(draw.rect.x) as i32,
                    y: texels(draw.rect.y) as i32,
                },
                extent: vk::Extent2D {
                    width: texels(draw.rect.w),
                    height: texels(draw.rect.h),
                },
            };
            let block = block_of(draw.ring, draw.tile, tiles, 0);
            chain(graph, block, statics[draw.ring], rect, true, RING_TEXELS);
        }
        for ring in 0..RING_COUNT {
            if plan.compose[ring] == 0 {
                continue;
            }
            let regions: Vec<_> = cache
                .ring(ring)
                .compose_copies(plan.compose[ring])
                .iter()
                .map(|c| {
                    (
                        vk::Offset2D {
                            x: c.from[0] as i32,
                            y: c.from[1] as i32,
                        },
                        vk::Offset2D {
                            x: c.to[0] as i32,
                            y: c.to[1] as i32,
                        },
                        vk::Extent2D {
                            width: c.size[0],
                            height: c.size[1],
                        },
                    )
                })
                .collect();
            let (from, to) = (statics[ring], composed[ring]);
            graph
                .pass("shadow/ring compose")
                .image(from, ImageAccess::TransferSrc)
                .image(to, ImageAccess::TransferDst)
                .run(move |resources, commands| {
                    commands.copy_depth_regions(
                        resources.image(from).raw,
                        resources.image(to).raw,
                        &regions,
                    );
                    Ok(())
                });
            if plan.movers[ring] {
                // Over the tiles laid again: the movers elsewhere stand as they stood.
                let [x, y, w, h] = crate::shadow_rings::Ring::tiles_bounds(plan.compose[ring]);
                let rect = vk::Rect2D {
                    offset: vk::Offset2D {
                        x: texels(x) as i32,
                        y: texels(y) as i32,
                    },
                    extent: vk::Extent2D {
                        width: texels(w),
                        height: texels(h),
                    },
                };
                let [wx, wy] = cache.ring(ring).window();
                let first = [wx + i64::from(x), wy + i64::from(y)];
                let block = block_of(ring, first, [w, h], OPTION_RING_MOVERS);
                chain(graph, block, to, rect, false, RING_TEXELS);
            }
        }
        // The heights seen from above (D-108, step 6): the rings' tiles under a sun straight up,
        // the casters that stay and nothing else, read wrapped as they are drawn. A level's tile
        // is drawn when the camera comes within its reach, and kept: nothing turns.
        let heights = self
            .heights
            .as_ref()
            .filter(|_| self.height_light_on)
            .map(|h| {
                use crate::shadow_rings::{DEPTH_HALF_RANGE, GpuHeightLevel, GpuHeightSet};
                let mut levels = self.height_cache.borrow_mut();
                for &(center, radius) in &atlas_changes {
                    levels.mark_changed(center, radius);
                }
                let height_plan = levels.plan(
                    camera,
                    DVec3::Y,
                    self.ring_budget,
                    RingMovers::None,
                    &[],
                    frame,
                    refresh,
                );
                let layers: [ImageHandle; crate::shadow_rings::HEIGHT_LEVELS] =
                    std::array::from_fn(|i| graph.import(&h.levels[i]));
                // What the frame draws of the levels (D-123): the tiles, whose highest points are
                // taken again, and the ground they cover where the closed crowns go by it (the
                // fine level's ground, the crowns' tops and undersides).
                let mut drawn = Vec::new();
                let mut ground: Vec<[DVec3; 2]> = Vec::new();
                for draw in &height_plan.draws {
                    drawn.push((draw.ring as u32, draw.rect));
                    if draw.ring == 0 {
                        ground.extend(
                            levels
                                .ring(0)
                                .tiles_corners(draw.tile, [draw.rect.w, draw.rect.h]),
                        );
                    }
                    let rect = vk::Rect2D {
                        offset: vk::Offset2D {
                            x: texels(draw.rect.x) as i32,
                            y: texels(draw.rect.y) as i32,
                        },
                        extent: vk::Extent2D {
                            width: texels(draw.rect.w),
                            height: texels(draw.rect.h),
                        },
                    };
                    let block = block_for(
                        levels.ring(draw.ring),
                        false,
                        draw.tile,
                        [draw.rect.w, draw.rect.h],
                        OPTION_RING_HEIGHTS,
                    );
                    chain(graph, block, layers[draw.ring], rect, true, RING_TEXELS);
                }
                // The plants' tops (#418), one level planned as the heights: what they leave out,
                // which a march goes through as half open.
                let mut crown_level = self.crown_cache.borrow_mut();
                let settings = self.height_settings;
                let crowns = if settings.crowns {
                    for &(center, radius) in &atlas_changes {
                        crown_level.mark_changed(center, radius);
                    }
                    let crown_plan = crown_level.plan(
                        camera,
                        DVec3::Y,
                        self.ring_budget,
                        RingMovers::None,
                        &[],
                        frame,
                        refresh,
                    );
                    let image = graph.import(&h.crowns);
                    for draw in &crown_plan.draws {
                        drawn.push((crate::shadow_rings::HEIGHT_LEVELS as u32, draw.rect));
                        ground.extend(
                            crown_level
                                .ring(0)
                                .tiles_corners(draw.tile, [draw.rect.w, draw.rect.h]),
                        );
                        let rect = vk::Rect2D {
                            offset: vk::Offset2D {
                                x: texels(draw.rect.x) as i32,
                                y: texels(draw.rect.y) as i32,
                            },
                            extent: vk::Extent2D {
                                width: texels(draw.rect.w),
                                height: texels(draw.rect.h),
                            },
                        };
                        let block = block_for(
                            crown_level.ring(draw.ring),
                            false,
                            draw.tile,
                            [draw.rect.w, draw.rect.h],
                            OPTION_RING_CROWNS,
                        );
                        chain(graph, block, image, rect, true, RING_TEXELS);
                    }
                    Some(image)
                } else {
                    // What changes while they are off is not told to them.
                    crown_level.clear();
                    None
                };
                // Their undersides (D-123): the same plants drawn from below, the lowest leaf in
                // each texel. A crown stands between the two: under a tree's edge, where its
                // crown rounds up, and not under a hedge's leaves to the ground.
                let mut under_level = self.underside_cache.borrow_mut();
                let undersides = if settings.crowns && settings.undersides {
                    for &(center, radius) in &atlas_changes {
                        under_level.mark_changed(center, radius);
                    }
                    let under_plan = under_level.plan(
                        camera,
                        DVec3::NEG_Y,
                        self.ring_budget,
                        RingMovers::None,
                        &[],
                        frame,
                        refresh,
                    );
                    let image = graph.import(&h.undersides);
                    for draw in &under_plan.draws {
                        ground.extend(
                            under_level
                                .ring(0)
                                .tiles_corners(draw.tile, [draw.rect.w, draw.rect.h]),
                        );
                        let rect = vk::Rect2D {
                            offset: vk::Offset2D {
                                x: texels(draw.rect.x) as i32,
                                y: texels(draw.rect.y) as i32,
                            },
                            extent: vk::Extent2D {
                                width: texels(draw.rect.w),
                                height: texels(draw.rect.h),
                            },
                        };
                        let block = block_for(
                            under_level.ring(draw.ring),
                            false,
                            draw.tile,
                            [draw.rect.w, draw.rect.h],
                            OPTION_RING_CROWNS,
                        );
                        chain(graph, block, image, rect, true, RING_TEXELS);
                    }
                    Some(image)
                } else {
                    under_level.clear();
                    None
                };
                // The crowns closed (D-123): made again over the ground a tile was drawn on this
                // frame, and a border round it that reads across its edge; all of them when
                // their floor moves with the camera's height.
                let closed = undersides.and(crowns).map(|_| graph.import(&h.closed));
                let mut close = Vec::new();
                if closed.is_some() {
                    let floor = h.closed_floor.get();
                    if floor.is_nan() || (camera.y - floor).abs() > CLOSED_FLOOR_REACH {
                        h.closed_floor
                            .set((camera.y / CLOSED_FLOOR_STEP).round() * CLOSED_FLOOR_STEP);
                        h.close_all.set(true);
                    }
                    let ring = crown_level.ring(0);
                    if h.close_all.replace(false) {
                        ground.clear();
                        ground.extend(ring.tiles_corners(
                            ring.window(),
                            [crate::shadow_rings::RING_TILES as u32; 2],
                        ));
                    }
                    let texel = ring.texel();
                    let border = crate::shadow_rings::CLOSE_BORDER;
                    for [a, b] in &ground {
                        let first = a.min(*b) - DVec3::splat(f64::from(border) * texel);
                        let size = (a.max(*b) - a.min(*b)) / texel;
                        close.push((
                            [
                                (first.x - camera.x + 0.5 * texel) as f32,
                                (first.z - camera.z + 0.5 * texel) as f32,
                            ],
                            [
                                size.x.round() as u32 + 2 * border,
                                size.z.round() as u32 + 2 * border,
                            ],
                        ));
                    }
                } else {
                    // What is drawn while they are off is not closed.
                    h.close_all.set(true);
                }
                let tops = settings.spread.then(|| graph.import_buffer(&h.tops));
                // The pyramids of highest points (D-124): with the closed crowns and the tiles'
                // tops, which the walk reads beside them.
                let pyramids = (settings.walk && closed.is_some() && tops.is_some()).then(|| {
                    (
                        std::array::from_fn(|i| graph.import(&h.pyramids[i])),
                        graph.import(&h.closed_pyramid),
                    )
                });
                let pyramid_all = pyramids.is_some() && !h.pyramids_made.replace(true);
                // The closed crowns' pyramid is made again where they are closed again: the
                // tiles of that ground, and one more all round for the border that reads across
                // a tile's edge. A bit a slot.
                let crown_tiles = if pyramids.is_some() && closed.is_some() {
                    let ring = crown_level.ring(0);
                    ground.iter().fold(0_u64, |tiles, [a, b]| {
                        ring.slots_round(*a, *b, 1)
                            .into_iter()
                            .fold(tiles, |tiles, [x, y]| {
                                tiles | 1 << (y * crate::shadow_rings::RING_TILES as u32 + x)
                            })
                    })
                } else {
                    0
                };
                if pyramids.is_none() {
                    h.pyramids_made.set(false);
                }
                let mut set = GpuHeightSet {
                    levels: [GpuHeightLevel::none(); crate::shadow_rings::HEIGHT_LEVELS],
                    crowns: crowns.map_or(GpuHeightLevel::none(), |_| {
                        crown_level.ring(0).heights(camera, h.crowns.sampled().0)
                    }),
                    undersides: undersides.map_or(GpuHeightLevel::none(), |_| {
                        under_level
                            .ring(0)
                            .heights(camera, h.undersides.sampled().0)
                    }),
                    range: (2.0 * DEPTH_HALF_RANGE) as f32,
                    crown_clear: settings.crown_clear.clamp(0.0, 1.0),
                    crown_density: settings.crown_density.max(0.0),
                    crown_through: settings.crown_through.clamp(0.0, 1.0),
                    closed: closed.map_or(u32::MAX, |_| h.closed.sampled().0),
                    closed_floor: (h.closed_floor.get() - camera.y) as f32,
                    tops: tops.map_or(0, |_| h.tops.address()),
                    closed_density: settings.closed_density.max(0.0),
                    closed_pyramid: pyramids.map_or(u32::MAX, |_| h.closed_pyramid.sampled().0),
                    pyramids: std::array::from_fn(|i| {
                        pyramids.map_or(u32::MAX, |_| h.pyramids[i].sampled().0)
                    }),
                };
                for (i, level) in set.levels.iter_mut().enumerate() {
                    *level = levels.ring(i).heights(camera, h.levels[i].sampled().0);
                }
                h.sets[slot.index].write(0, &[set]);
                h.light.prepare(
                    graph,
                    crate::height_light::HeightPrepare {
                        set: h.sets[slot.index].address(),
                        layers,
                        crowns,
                        undersides,
                        closed,
                        close,
                        tops,
                        drawn,
                        pyramids,
                        pyramid_all,
                        crown_tiles,
                    },
                );
                crate::height_light::CityHeights {
                    set: h.sets[slot.index].address(),
                    layers,
                    crowns,
                    closed,
                    tops,
                    pyramids,
                }
            });
        // The lamps' atlas (D-108, step 2), as the rings: what stays, laid, the movers over it.
        // Turned on again, what it holds can't be trusted: what changed meanwhile was not told to it.
        let atlas_resumed = self.atlas_on && !self.atlas_ran.get();
        self.atlas_ran.set(self.atlas_on);
        let atlas_handle = self.atlas_on.then(|| {
            use crate::shadow_atlas::{ATLAS_TEXELS, AtlasDraw, AtlasView, GpuAtlasHead};
            let lamps = scene.atlas_lamps.borrow();
            let origin = scene.origin.to_f64();
            let in_scene = |list: &[(DVec3, f64)]| -> Vec<(Vec3, f32)> {
                list.iter()
                    .map(|(c, r)| ((*c - origin).as_vec3(), *r as f32))
                    .collect()
            };
            let view = AtlasView {
                camera: params.cull.position.relative_to(scene.origin),
                planes: frustum_planes(params.cull.view_proj),
                pixels: params.cull.p11 * 0.5 * extent_height,
            };
            let mut atlas = self.lamp_atlas.borrow_mut();
            if atlas_resumed {
                atlas.clear();
            }
            if refresh {
                atlas.refresh_turn();
            }
            // Within the chains the rings left: a static face takes one, and its laying another.
            let left = (chains_for_shadows - index.get()) as usize;
            let atlas_statics = self.atlas_budget.min(left / 2);
            let atlas_movers = self.atlas_mover_budget.min(left - 2 * atlas_statics);
            let atlas_plan = atlas.plan(
                &lamps,
                view,
                &in_scene(&atlas_changes),
                &in_scene(&moved),
                atlas_statics,
                atlas_movers,
            );
            let (from, to) = (
                graph.import(&gpu.atlas_static),
                graph.import(&gpu.atlas_composed),
            );
            let slot_rect = |d: &AtlasDraw| vk::Rect2D {
                offset: vk::Offset2D {
                    x: d.slot[0] as i32,
                    y: d.slot[1] as i32,
                },
                extent: vk::Extent2D {
                    width: d.slot[2],
                    height: d.slot[2],
                },
            };
            let (first, end) = scene
                .movers
                .as_ref()
                .map_or((0, 0), |m| (m.first, m.first + m.len() as u32));
            let block_of_lamp = |d: &AtlasDraw, layer: u32| {
                let p = d.lamp.position_radius;
                let position = scene.origin.offset(Vec3::new(p[0], p[1], p[2]));
                let mut planes = frustum_planes(d.view_proj);
                planes[5] = [
                    -d.forward.x,
                    -d.forward.y,
                    -d.forward.z,
                    d.lamp.colour_reach[3],
                ];
                GpuFrame {
                    view_proj: d.view_proj.to_cols_array(),
                    cull_view_proj: d.view_proj.to_cols_array(),
                    cull_view: d.view.to_cols_array(),
                    planes,
                    camera_cell: position.cell.extend(0).to_array(),
                    camera_in_scene: [p[0], p[1], p[2], 0.0],
                    camera_local: position.local.to_array(),
                    flags: (base.flags
                        & (keep | FLAG_STREAMING | FLAG_INSTANCE_CELLS | FLAG_CUTOUTS))
                        | CullFlags::FRUSTUM,
                    pass: PASS_SINGLE,
                    p00: d.scale,
                    p11: d.scale,
                    viewport_height: d.slot[2] as f32,
                    znear: d.near,
                    lod_threshold: self.ring_lod,
                    target_width: d.slot[2],
                    target_height: d.slot[2],
                    work_capacity: work,
                    visible_capacity: visible,
                    cluster_groups: cull_groups(work),
                    page_need: 0,
                    ladder: 0,
                    options: OPTION_RING | layer,
                    ring_mover_first: first,
                    ring_mover_end: end,
                    ..base
                }
            };
            for draw in &atlas_plan.statics {
                chain(
                    graph,
                    block_of_lamp(draw, 0),
                    from,
                    slot_rect(draw),
                    true,
                    ATLAS_TEXELS,
                );
            }
            if !atlas_plan.copies.is_empty() {
                let regions: Vec<_> = atlas_plan
                    .copies
                    .iter()
                    .map(|c| {
                        let at = vk::Offset2D {
                            x: c[0] as i32,
                            y: c[1] as i32,
                        };
                        (
                            at,
                            at,
                            vk::Extent2D {
                                width: c[2],
                                height: c[2],
                            },
                        )
                    })
                    .collect();
                graph
                    .pass("shadow/atlas compose")
                    .image(from, ImageAccess::TransferSrc)
                    .image(to, ImageAccess::TransferDst)
                    .run(move |resources, commands| {
                        commands.copy_depth_regions(
                            resources.image(from).raw,
                            resources.image(to).raw,
                            &regions,
                        );
                        Ok(())
                    });
            }
            if movers != RingMovers::None {
                for draw in &atlas_plan.movers {
                    chain(
                        graph,
                        block_of_lamp(draw, OPTION_RING_MOVERS),
                        to,
                        slot_rect(draw),
                        false,
                        ATLAS_TEXELS,
                    );
                }
            }
            let (records, faces) = atlas.tables(&lamps);
            let table = &gpu.atlas_sets[slot.index];
            let head = std::mem::size_of::<GpuAtlasHead>() as u64;
            table.write(
                0,
                &[GpuAtlasHead {
                    image: gpu.atlas_composed.sampled().0,
                    texels: ATLAS_TEXELS as f32,
                    pad: [0; 2],
                }],
            );
            table.write(head, &records);
            table.write(
                head + (crate::lamps::LAMP_CAPACITY
                    * std::mem::size_of::<crate::shadow_atlas::GpuAtlasLamp>())
                    as u64,
                &faces,
            );
            to
        });
        let mut closing = graph.pass("shadow/ring clears");
        for buffer in ring_io.transients() {
            closing = closing.buffer(buffer, BufferAccess::TransferSrc);
        }
        closing.run(|_, _| Ok(()));
        // What the shading reads.
        let mut rings = [crate::shadow_rings::GpuShadowRing::none(); RING_COUNT];
        for (i, ring) in rings.iter_mut().enumerate() {
            *ring = cache.ring(i).sampling(camera, gpu.composed[i].sampled().0);
        }
        let filter = self.ring_filter;
        gpu.sets[slot.index].write(
            0,
            &[GpuRingSet {
                rings,
                tan_radius: self.sun_angular_radius.tan(),
                search_taps: filter.search_taps,
                filter_taps: filter.filter_taps,
                max_radius: filter.max_radius,
                search_reach: filter.search_reach,
                bias: filter.bias,
                normal_offset: filter.normal_offset,
                contact_steps: filter.contact_steps,
                contact_reach: filter.contact_reach,
                contact_thickness: filter.contact_thickness,
                contact_far: filter.contact_far,
            }],
        );
        let ring_frame = RingFrame {
            composed: std::array::from_fn(|i| composed[i]),
            set: gpu.sets[slot.index].address(),
            atlas: atlas_handle,
            stats: ring_io.stats,
            instances: ring_io.instances,
            cells: ring_io.cells,
            heights,
        };
        if self.ring_denoised {
            return Some((None, ring_frame));
        }
        let extent = params.extent;
        let output = graph.transient(TransientDesc {
            name: "sun shadow of the rings",
            width: extent.width,
            height: extent.height,
            format: vk::Format::R32_SFLOAT,
            usage: vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        });
        let frame_address = self.frame_address(slot);
        let set = gpu.sets[slot.index].address();
        let pipeline = &gpu.sample;
        let mut builder = graph
            .pass("shadow/rings")
            .image(io.visibility, ImageAccess::Sampled(compute))
            .image(io.depth, ImageAccess::Sampled(compute))
            .image(output, ImageAccess::StorageWrite(compute))
            .buffer(io.visible, BufferAccess::ShaderRead(compute))
            .buffer(io.pool, BufferAccess::ShaderRead(compute))
            .buffer(io.page_table, BufferAccess::ShaderRead(compute))
            .buffer_if(io.instances, BufferAccess::ShaderRead(compute));
        for image in &composed {
            builder = builder.image(*image, ImageAccess::Sampled(compute));
        }
        let (visibility, depth) = (io.visibility, io.depth);
        builder.run(move |resources, commands| {
            commands.bind_pipeline(pipeline);
            commands.push_constants(
                pipeline,
                &RingPush {
                    frame: frame_address,
                    set,
                    vis_image: resources.sampled(visibility).0,
                    out_image: resources.storage(output, 0).0,
                    width: extent.width,
                    height: extent.height,
                    depth_image: resources.sampled(depth).0,
                    pad: [0; 3],
                },
            );
            commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
            Ok(())
        });
        Some((Some(output), ring_frame))
    }

    /// The transients one frame's chain of draws (a ring's, a lamp's, a cube's) share.
    #[allow(clippy::too_many_arguments)]
    fn ring_lists_for<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        scene: &'f MeshletScene,
        [work, visible]: [u32; 2],
        cells: bool,
        stats: forge_gpu::BufferHandle,
        pool: forge_gpu::BufferHandle,
        page_table: forge_gpu::BufferHandle,
        instances: Option<forge_gpu::BufferHandle>,
        cell_table: Option<forge_gpu::BufferHandle>,
    ) -> RingIo {
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let args = storage | vk::BufferUsageFlags::INDIRECT_BUFFER;
        let buffer = |graph: &mut FrameGraph<'f>, name: &'static str, size: u64, usage| {
            graph.transient_buffer(TransientBufferDesc { name, size, usage })
        };
        let room = transient_instances(scene.instance_count).div_ceil(64);
        RingIo {
            work: buffer(graph, "ring work list", u64::from(work) * 8, storage),
            roots: buffer(graph, "ring root list", u64::from(work) * 8, storage),
            cluster_lookback: buffer(
                graph,
                "ring cluster status words",
                cull_lookback_bytes(work),
                storage,
            ),
            lookback: buffer(
                graph,
                "ring instance status words",
                LOOKBACK_RUNS * room * 8,
                storage,
            ),
            indirect: buffer(
                graph,
                "ring cull grid",
                std::mem::size_of_val(&INDIRECT_START) as u64,
                args,
            ),
            clusters: buffer(
                graph,
                "ring draw grids",
                std::mem::size_of_val(&CLUSTER_ARGS_START) as u64,
                args,
            ),
            cell_list: cells.then(|| {
                buffer(
                    graph,
                    "ring cell lists",
                    4 * (CELL_LIST_WORDS + 2 * room.max(1)),
                    args,
                )
            }),
            draws: (self.path == GeometryPath::IndirectCount).then(|| {
                buffer(
                    graph,
                    "ring cluster draws",
                    2 * u64::from(visible) * u64::from(DRAW_COMMAND_BYTES),
                    args,
                )
            }),
            visible: buffer(
                graph,
                "ring visible clusters",
                u64::from(visible) * 8,
                storage,
            ),
            raster: buffer(
                graph,
                "ring raster lists",
                2 * u64::from(visible) * 4,
                storage,
            ),
            stats,
            pool,
            page_table,
            instances,
            cells: cell_table,
        }
    }

    /// One draw of a ring: its culls, as the camera's with the ring's block, then its depth.
    #[allow(clippy::too_many_arguments)]
    fn ring_chain<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        gpu: &'f ShadowRingsGpu,
        slot: FrameSlot,
        scene: &'f MeshletScene,
        io: RingIo,
        chain: RingChain,
    ) {
        use vk::PipelineStageFlags2 as S;
        let compute = S::COMPUTE_SHADER;
        let blocks: &'f Buffer = &gpu.blocks[slot.index];
        let offset = chain.index * FRAME_BLOCK_STRIDE;
        let address = blocks.address() + offset;
        let mut block = chain.block;
        block.stats = gpu.stats[slot.index].address() + chain.index * STATS_BYTES;
        let cells = io.cell_list.is_some();
        let mut clears = graph
            .pass("shadow/ring clears")
            .buffer(io.indirect, BufferAccess::TransferDst)
            .buffer(io.clusters, BufferAccess::TransferDst)
            .buffer(io.lookback, BufferAccess::TransferDst)
            .buffer(io.cluster_lookback, BufferAccess::TransferDst);
        if let Some(list) = io.cell_list {
            clears = clears.buffer(list, BufferAccess::TransferDst);
        }
        clears.run(move |resources, commands| {
            let mut b = block;
            let (lookback, cluster_lookback) = (
                resources.buffer(io.lookback),
                resources.buffer(io.cluster_lookback),
            );
            b.lookback = lookback.address();
            b.cluster_lookback = cluster_lookback.address();
            b.work = resources.buffer(io.work).address();
            b.roots = resources.buffer(io.roots).address();
            b.visible = resources.buffer(io.visible).address();
            b.raster = resources.buffer(io.raster).address();
            b.indirect = resources.buffer(io.indirect).address();
            b.clusters = resources.buffer(io.clusters).address();
            b.draws = io.draws.map_or(0, |h| resources.buffer(h).address());
            b.cell_list = io.cell_list.map_or(0, |h| resources.buffer(h).address());
            b.rejects = 0;
            b.deferred = 0;
            blocks.write(offset, &[b]);
            commands.update_buffer(resources.buffer(io.indirect), 0, &INDIRECT_START);
            commands.update_buffer(resources.buffer(io.clusters), 0, &CLUSTER_ARGS_START);
            if let Some(list) = io.cell_list {
                commands.update_buffer(resources.buffer(list), 0, &CELL_LIST_START);
            }
            commands.fill_buffer(lookback, 0, lookback.size() & !3, 0);
            commands.fill_buffer(cluster_lookback, 0, cluster_lookback.size() & !3, 0);
            Ok(())
        });
        if let Some(list) = io.cell_list {
            let pipeline = &self.pipeline_cell_cull;
            graph
                .pass("shadow/ring cull")
                .buffer(list, BufferAccess::ShaderReadWrite(compute))
                .buffer(io.lookback, BufferAccess::ShaderReadWrite(compute))
                .buffer(io.stats, BufferAccess::ShaderReadWrite(compute))
                .buffer_if(io.cells, BufferAccess::ShaderRead(compute))
                .buffer_if(io.instances, BufferAccess::ShaderRead(compute))
                .run(move |_, commands| {
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(pipeline, &self.push(address));
                    commands.dispatch(scene.instance_count.div_ceil(64).div_ceil(64).max(1), 1, 1);
                    Ok(())
                });
        }
        let instances = &self.pipeline_cull;
        let instance_groups = scene.instance_count.div_ceil(64).max(1);
        let mut builder = graph
            .pass("shadow/ring cull")
            .buffer(io.work, BufferAccess::ShaderWrite(compute))
            .buffer(io.roots, BufferAccess::ShaderWrite(compute))
            .buffer(io.indirect, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.lookback, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.stats, BufferAccess::ShaderReadWrite(compute))
            .buffer_if(io.instances, BufferAccess::ShaderRead(compute));
        if let Some(list) = io.cell_list {
            builder = builder.buffer(list, BufferAccess::IndirectArgsAndShaderRead(compute));
        }
        let cell_list = io.cell_list;
        builder.run(move |resources, commands| {
            commands.bind_pipeline(instances);
            commands.push_constants(instances, &self.push(address));
            match cell_list {
                Some(list) if cells => commands.dispatch_indirect(resources.buffer(list), 0),
                _ => commands.dispatch(instance_groups, 1, 1),
            }
            Ok(())
        });
        let clusters = if scene.streamer.is_some() {
            &self.pipeline_cluster_cull_streamed
        } else {
            &self.pipeline_cluster_cull
        };
        let mut builder = graph
            .pass("shadow/ring cull")
            .buffer(
                io.indirect,
                BufferAccess::IndirectArgsAndShaderRead(compute),
            )
            .buffer(io.work, BufferAccess::ShaderRead(compute))
            .buffer(io.roots, BufferAccess::ShaderRead(compute))
            .buffer(io.clusters, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.cluster_lookback, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.visible, BufferAccess::ShaderWrite(compute))
            .buffer(io.raster, BufferAccess::ShaderWrite(compute))
            .buffer(io.stats, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.page_table, BufferAccess::ShaderRead(compute))
            .buffer_if(io.instances, BufferAccess::ShaderRead(compute));
        if let Some(draws) = io.draws {
            builder = builder.buffer(draws, BufferAccess::ShaderWrite(compute));
        }
        builder.run(move |resources, commands| {
            commands.bind_pipeline(clusters);
            commands.push_constants(clusters, &self.push(address));
            commands.dispatch_indirect(resources.buffer(io.indirect), 0);
            Ok(())
        });

        let capture = chain.capture;
        let solid = if capture.is_some() {
            &self.pipeline_solid
        } else {
            &gpu.solid
        };
        let cutouts = scene.cutout_raster().then_some(if capture.is_some() {
            &self.pipeline_cutouts
        } else {
            &gpu.cutouts
        });
        let triangles: &'f Buffer = &scene.pool;
        let capacity = block.visible_capacity;
        let fragment = if cutouts.is_some() {
            S::FRAGMENT_SHADER
        } else {
            S::NONE
        };
        let RingChain {
            target,
            rect,
            clear,
            area,
            ..
        } = chain;
        let mut builder = graph.pass("shadow/ring draw");
        builder = match io.draws {
            None => builder
                .buffer(
                    io.clusters,
                    BufferAccess::IndirectArgsAndShaderRead(S::MESH_SHADER_EXT),
                )
                .buffer(io.raster, BufferAccess::ShaderRead(S::MESH_SHADER_EXT))
                .buffer(
                    io.visible,
                    BufferAccess::ShaderRead(S::MESH_SHADER_EXT | fragment),
                )
                .buffer(io.pool, BufferAccess::ShaderRead(S::MESH_SHADER_EXT))
                .buffer(io.page_table, BufferAccess::ShaderRead(S::MESH_SHADER_EXT))
                .buffer_if(
                    io.instances,
                    BufferAccess::ShaderRead(S::MESH_SHADER_EXT | fragment),
                ),
            Some(draws) => builder
                .buffer(io.clusters, BufferAccess::IndirectArgs)
                .buffer(draws, BufferAccess::IndirectArgs)
                .buffer(
                    io.visible,
                    BufferAccess::ShaderRead(S::VERTEX_SHADER | fragment),
                )
                .buffer(io.pool, BufferAccess::IndexAndShaderRead(S::VERTEX_SHADER))
                .buffer_if(
                    io.instances,
                    BufferAccess::ShaderRead(S::VERTEX_SHADER | fragment),
                ),
        };
        builder
            .image(target, ImageAccess::DepthAttachment)
            .with(|b| match capture {
                Some(vis) => b.image(vis, ImageAccess::ColorAttachment),
                None => b,
            })
            .run(move |resources, commands| {
                // A face has its own target: the camera's pipelines must not also write the
                // camera's 64-bit visibility, a buffer of its size.
                let push = if capture.is_some() {
                    Push {
                        vis64: 0,
                        target_width: area,
                        ..self.push(address)
                    }
                } else {
                    self.push(address)
                };
                let depth = vk::RenderingAttachmentInfo::default()
                    .image_view(resources.view(target))
                    .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::LOAD)
                    .store_op(vk::AttachmentStoreOp::STORE);
                let colours: Vec<vk::RenderingAttachmentInfo> = capture
                    .map(|vis| {
                        vk::RenderingAttachmentInfo::default()
                            .image_view(resources.view(vis))
                            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                            .load_op(vk::AttachmentLoadOp::CLEAR)
                            .store_op(vk::AttachmentStoreOp::STORE)
                            .clear_value(vk::ClearValue {
                                color: vk::ClearColorValue {
                                    uint32: [u32::MAX; 4],
                                },
                            })
                    })
                    .into_iter()
                    .collect();
                let info = vk::RenderingInfo::default()
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D::default(),
                        extent: vk::Extent2D {
                            width: area,
                            height: area,
                        },
                    })
                    .layer_count(1)
                    .color_attachments(&colours)
                    .depth_attachment(&depth);
                commands.begin_rendering(&info);
                if capture.is_some() {
                    // The camera's pipelines, whose faces wind as the camera's flipped view has them.
                    commands.set_viewport_full(rect.extent);
                } else {
                    commands.set_viewport_rect(rect);
                }
                if clear {
                    commands.clear_depth_rect(rect, 0.0);
                }
                let grids = resources.buffer(io.clusters);
                let mut result = Ok(());
                let lists = std::iter::once((solid, 0)).chain(cutouts.map(|p| (p, 1)));
                for (pipeline, list) in lists {
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(pipeline, &push);
                    let grid = list * CLUSTER_ARGS_CUTOUT_BYTES;
                    result = result.and(match io.draws {
                        None => commands.draw_mesh_tasks_indirect(grids, grid),
                        Some(draws) => {
                            let draws = resources.buffer(draws);
                            commands.bind_index_buffer(triangles, 0, vk::IndexType::UINT8_KHR);
                            commands.draw_indexed_indirect_count(
                                draws,
                                list * u64::from(capacity) * u64::from(DRAW_COMMAND_BYTES),
                                grids,
                                grid + 12,
                                capacity,
                                DRAW_COMMAND_BYTES,
                            );
                            Ok(())
                        }
                    });
                }
                commands.end_rendering();
                result
            });
    }

    /// Once the last cull has written the page needs: copies them into this slot's readback
    /// for the streamer (`crate::streaming`), under the last cull's label.
    fn need_readback_passes<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        label: &'static str,
        io: MeshPassIo,
        scene: &'f MeshletScene,
        slot: FrameSlot,
    ) {
        let (Some(streamer), Some(need), Some(readback)) =
            (scene.streamer.as_ref(), io.need, io.need_readback)
        else {
            return;
        };
        let (src, dst) = (&streamer.need_buffer, &streamer.readback[slot.index]);
        let bytes = u64::from(scene.page_count.max(1)) * 4;
        graph
            .pass(label)
            .buffer(need, BufferAccess::TransferSrc)
            .buffer(readback, BufferAccess::TransferDst)
            .run(move |_, commands| {
                commands.copy_buffer(src, dst, bytes);
                Ok(())
            });
        graph
            .pass(label)
            .buffer(readback, BufferAccess::HostRead)
            .run(|_, _| Ok(()));
    }

    /// Declares "ao/thin mask" (D-117): per pixel of the visibility buffer, 1 where it shows a
    /// thin occluder's row (`RenderLayer::thin_occluder`), else 0, an r32f image of the frame's
    /// size for [`crate::GtaoParams::thin_mask`]. `None` in a scene without any.
    pub fn thin_mask<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        scene: &'f MeshletScene,
        targets: &DrawTargets,
    ) -> Option<ImageHandle> {
        if !scene.thin_occluders {
            return None;
        }
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let extent = self.extent;
        let mask = graph.transient(TransientDesc {
            name: "ao thin mask",
            width: extent.width,
            height: extent.height,
            format: vk::Format::R32_SFLOAT,
            usage: vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        });
        let frame = self.frame_address(slot);
        let pipeline = &self.pipeline_thin_mask;
        let visibility = targets.visibility;
        graph
            .pass("ao/thin mask")
            .image(visibility, ImageAccess::Sampled(compute))
            .image(mask, ImageAccess::StorageWrite(compute))
            .buffer(targets.visible_list, BufferAccess::ShaderRead(compute))
            .buffer_if(
                targets.movers.map(|m| m.instances),
                BufferAccess::ShaderRead(compute),
            )
            .run(move |resources, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(
                    pipeline,
                    &ThinMaskPush {
                        frame,
                        visibility: resources.sampled(visibility).0,
                        mask: resources.storage(mask, 0).0,
                        width: extent.width,
                        height: extent.height,
                    },
                );
                commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
                Ok(())
            });
        Some(mask)
    }

    /// Writes the movers' motion over the camera's into `motion` (#79, `mover_motion_main`):
    /// for the pixels a mover shows, where its transform of the frame before held the point.
    /// `view_proj` is this frame's unjittered camera-relative view-projection,
    /// `previous_from_current` the previous unjittered clip from this frame's and `jitter` this
    /// frame's, in pixels (`crate::TaaFrame`). Nothing without movers.
    #[allow(clippy::too_many_arguments)]
    pub fn mover_motion<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        scene: &'f MeshletScene,
        targets: &DrawTargets,
        motion: ImageHandle,
        view_proj: Mat4,
        previous_from_current: Mat4,
        jitter: Vec2,
    ) {
        let (Some(movers), Some(instances)) = (&scene.movers, targets.movers.map(|m| m.instances))
        else {
            return;
        };
        // Standing as they stood (#198): the camera's motion is theirs.
        if movers.skipped.get() {
            return;
        }
        let block: &'f Buffer = &self.mover_motion_blocks[slot.index];
        let address = block.address();
        let frame = self.frame_address(slot);
        let previous = movers.ring[movers.previous.get()].address();
        let (first, count) = (movers.first, movers.len() as u32);
        let extent = self.extent;
        let pipeline = &self.pipeline_mover_motion;
        let (visibility, depth) = (targets.visibility, targets.depth);
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        // Skinned meshes (#165): the vertices' positions now (the pool) and before.
        let skins = scene.skins.as_ref();
        let skin_previous = skins.map(|s| graph.import_buffer(&s.previous));
        let (skin_clusters, skin_previous_address) =
            skins.map_or((0, 0), |s| (s.clusters_address(), s.previous.address()));
        graph
            .pass("movers/motion")
            .image(visibility, ImageAccess::Sampled(compute))
            .image(depth, ImageAccess::Sampled(compute))
            .image(motion, ImageAccess::StorageReadWrite(compute))
            .buffer(targets.visible_list, BufferAccess::ShaderRead(compute))
            .buffer(instances, BufferAccess::ShaderRead(compute))
            .buffer_if(skin_previous, BufferAccess::ShaderRead(compute))
            .buffer_if(
                skins.map(|_| targets.pages),
                BufferAccess::ShaderRead(compute),
            )
            .buffer_if(
                skins.map(|_| targets.page_table),
                BufferAccess::ShaderRead(compute),
            )
            .run(move |resources, commands| {
                block.write(
                    0,
                    &[GpuMoverMotion {
                        relative_from_clip: view_proj.inverse().to_cols_array(),
                        previous_from_relative: (previous_from_current * view_proj).to_cols_array(),
                        frame,
                        previous,
                        visibility: resources.sampled(visibility).0,
                        depth: resources.sampled(depth).0,
                        motion: resources.storage(motion, 0).0,
                        first,
                        count,
                        width: extent.width,
                        height: extent.height,
                        jitter: jitter.to_array(),
                        skinned: u32::from(skin_clusters != 0),
                        skin_clusters,
                        skin_previous: skin_previous_address,
                        pad: [0; 2],
                    }],
                );
                commands.bind_pipeline(pipeline);
                commands.push_constants(pipeline, &address);
                commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
                Ok(())
            });
    }

    /// Declares "shadow/trace" (#172, D-049): per pixel of the visibility buffer, one ray to a
    /// point of the sun's disc of `tan_radius` (tan of its angular radius), written as NVIDIA's
    /// SIGMA reads it ([`SunShadowRays`]). With `closest` the ray keeps the closest occluder
    /// (SIGMA sizes the penumbra from its distance); without, the first hit ends it (AMD's
    /// FidelityFX denoiser, #173). `view_z` is the third row of the view matrix the denoiser is
    /// given (camera-relative metres to view z). `None` on a device without ray queries.
    #[allow(clippy::too_many_arguments)]
    pub fn trace_sun_shadow<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        targets: DrawTargets,
        extent: vk::Extent2D,
        view_z: Vec4,
        tan_radius: f32,
        closest: bool,
    ) -> Option<SunShadowRays> {
        let ring_gpu = targets.rings.zip(self.rings.as_ref());
        if ring_gpu.is_none() && self.pipeline_sun_shadow.is_none() {
            return None;
        }
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let image = |name: &'static str, format: vk::Format| TransientDesc {
            name,
            width: extent.width,
            height: extent.height,
            format,
            usage: vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        };
        let rays = SunShadowRays {
            penumbra: graph.transient(image("sun penumbra", forge_gpu::nrd::PENUMBRA_FORMAT)),
            normal_roughness: graph.transient(image(
                "sun shadow normals",
                forge_gpu::nrd::NORMAL_ROUGHNESS_FORMAT,
            )),
            view_z: graph.transient(image("sun shadow view z", forge_gpu::nrd::VIEW_Z_FORMAT)),
        };
        let frame = self.frame_buffers[slot.index].address();
        // The rings in the rays' place (D-108): the same images, the denoisers none the wiser.
        if let Some((ring_frame, gpu)) = ring_gpu {
            let pipeline = &gpu.trace;
            let mut builder = graph
                .pass("shadow/ring samples")
                .image(targets.visibility, ImageAccess::Sampled(compute))
                .image(targets.depth, ImageAccess::Sampled(compute))
                .image(rays.penumbra, ImageAccess::StorageWrite(compute))
                .image(rays.normal_roughness, ImageAccess::StorageWrite(compute))
                .image(rays.view_z, ImageAccess::StorageWrite(compute))
                .buffer(targets.visible_list, BufferAccess::ShaderRead(compute))
                .buffer(targets.pages, BufferAccess::ShaderRead(compute))
                .buffer(targets.page_table, BufferAccess::ShaderRead(compute))
                .buffer_if(
                    targets.movers.map(|m| m.instances),
                    BufferAccess::ShaderRead(compute),
                );
            for image in ring_frame.composed {
                builder = builder.image(image, ImageAccess::Sampled(compute));
            }
            builder.run(move |resources, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(
                    pipeline,
                    &RingTracePush {
                        view_z: view_z.to_array(),
                        frame,
                        set: ring_frame.set,
                        vis_image: resources.sampled(targets.visibility).0,
                        penumbra_image: resources.storage(rays.penumbra, 0).0,
                        normal_image: resources.storage(rays.normal_roughness, 0).0,
                        view_z_image: resources.storage(rays.view_z, 0).0,
                        width: extent.width,
                        height: extent.height,
                        closest: closest as u32,
                        depth_image: resources.sampled(targets.depth).0,
                    },
                );
                commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
                Ok(())
            });
            let _ = tan_radius;
            return Some(rays);
        }
        let pipeline = self.pipeline_sun_shadow.as_ref()?;
        graph
            .pass("shadow/trace")
            .image(targets.visibility, ImageAccess::Sampled(compute))
            .image(rays.penumbra, ImageAccess::StorageWrite(compute))
            .image(rays.normal_roughness, ImageAccess::StorageWrite(compute))
            .image(rays.view_z, ImageAccess::StorageWrite(compute))
            .buffer(targets.visible_list, BufferAccess::ShaderRead(compute))
            .buffer(targets.pages, BufferAccess::ShaderRead(compute))
            .buffer(targets.page_table, BufferAccess::ShaderRead(compute))
            .with(|b| MoversFrame::declare(targets.movers, b, compute, true))
            .run(move |resources, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(
                    pipeline,
                    &SunShadowPush {
                        view_z: view_z.to_array(),
                        frame,
                        vis_image: resources.sampled(targets.visibility).0,
                        penumbra_image: resources.storage(rays.penumbra, 0).0,
                        normal_image: resources.storage(rays.normal_roughness, 0).0,
                        view_z_image: resources.storage(rays.view_z, 0).0,
                        width: extent.width,
                        height: extent.height,
                        tan_radius,
                        closest: closest as u32,
                        pad: [0; 2],
                    },
                );
                commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
                Ok(())
            });
        Some(rays)
    }

    /// Declares "gi/trace" (D-088): per pixel of the visibility buffer, one cosine-weighted ray to
    /// the scene's end, its hit lit by the sun, the lamps and D-088's surface `cache` (or SHaRC's
    /// voxels, `sharc`, read by its own build of the pass; or NRC's queries, `nrc`, made by its own
    /// build, whose answers [`crate::NrcLight::train_and_resolve`] adds after) where it holds light
    /// there, else `probes` (the sky's irradiance without), a miss by `sky`
    /// ([`AmbientLight::diffuse_bounce`]):
    /// in YCoCg, with the ray's normalised length, every pixel's own: for NVIDIA's REBLUR with
    /// `denoiser` ([`crate::DiffuseDenoiser`]), else read as traced. `None` on a device without
    /// ray queries.
    #[allow(clippy::too_many_arguments)]
    pub fn trace_diffuse<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        targets: DrawTargets,
        extent: vk::Extent2D,
        sky: crate::SkyLight,
        probes: Option<ProbeLight>,
        cache: Option<crate::CacheLight>,
        sharc: Option<crate::SharcLight<'f>>,
        nrc: Option<crate::NrcLight<'f>>,
        denoiser: Option<DiffuseForDenoiser>,
    ) -> Option<ImageHandle> {
        let pipeline = match (sharc, nrc) {
            (_, Some(n)) => n.trace,
            (Some(s), None) => s.trace,
            (None, None) => self.pipeline_diffuse_trace.as_ref()?,
        };
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let bounce = graph.transient(TransientDesc {
            name: "diffuse bounce",
            width: extent.width,
            height: extent.height,
            format: forge_gpu::nrd::RADIANCE_FORMAT,
            usage: vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        });
        let frame = self.frame_buffers[slot.index].address();
        // Behind a full barrier (#349's): its image shares memory with the lamps' shadow rays'
        // (`lamp_shadows`), whose texels came back over its last rows in the village's rooms with
        // the graph's own barriers alone (2026-10-30, a band at the frame's foot under REBLUR).
        let mut builder = graph
            .pass("gi/trace")
            .full_barrier()
            .image(targets.visibility, ImageAccess::Sampled(compute))
            .image(bounce, ImageAccess::StorageWrite(compute))
            .buffer(targets.visible_list, BufferAccess::ShaderRead(compute))
            .buffer(targets.pages, BufferAccess::ShaderRead(compute))
            .buffer(targets.page_table, BufferAccess::ShaderRead(compute))
            .with(|b| MoversFrame::declare(targets.movers, b, compute, true))
            .buffer(sky.buffer, BufferAccess::ShaderRead(compute))
            .image(sky.table, ImageAccess::Sampled(compute));
        if let Some(p) = probes {
            builder = builder
                .buffer(p.data, BufferAccess::ShaderRead(compute))
                .buffer(p.region, BufferAccess::ShaderRead(compute))
                .with(|b| p.declare_tables(b, compute))
                .image(p.irradiance, ImageAccess::Sampled(compute))
                .image(p.distance, ImageAccess::Sampled(compute));
        }
        if let Some(c) = cache {
            builder = c.declare(builder, compute);
        }
        if let Some(s) = sharc {
            builder = builder
                .buffer(s.keys, BufferAccess::ShaderRead(compute))
                .buffer(s.resolved, BufferAccess::ShaderRead(compute));
        }
        if let Some(n) = nrc {
            builder = builder
                .buffer(n.query_path_info, BufferAccess::ShaderWrite(compute))
                .buffer(n.query_radiance_params, BufferAccess::ShaderWrite(compute))
                .buffer(n.counter, BufferAccess::ShaderReadWrite(compute));
        }
        builder.run(move |resources, commands| {
            commands.bind_pipeline(pipeline);
            let (view_z, hit_distance) = match denoiser {
                Some(d) => (
                    d.view_z.to_array(),
                    [d.hit_distance[0], d.hit_distance[1], d.hit_distance[2], 0.0],
                ),
                None => DiffuseForDenoiser::none(),
            };
            commands.push_constants(
                pipeline,
                &DiffuseTracePush {
                    view_z,
                    hit_distance,
                    frame,
                    sky: sky.address,
                    probes: probes.map_or(0, |p| p.address),
                    cache: cache.map_or(0, |c| c.address),
                    vis_image: resources.sampled(targets.visibility).0,
                    bounce_image: resources.storage(bounce, 0).0,
                    width: extent.width,
                    height: extent.height,
                    sharc: sharc.map_or(0, |s| s.address),
                    nrc: nrc.map_or(0, |n| n.address),
                },
            );
            commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
            Ok(())
        });
        Some(bounce)
    }

    /// Declares the lamps' penumbra filter (D-065, `research/lamp-penumbra-denoising.md` §7), for
    /// the resolve's [`AmbientLight::lamp_shadows`] ([`LampShadows::share`]):
    /// - "shadow/lamp rays": per pixel of the visibility buffer, the shadow rays the resolve traced
    ///   to the lamps it picks, aimed at a table of stratified disc points interleaved over 4 × 4
    ///   pixels and TAA's cycle; it writes the share of their light that reaches the pixel.
    /// - "shadow/lamp filter": that share averaged over a fixed 7 × 7 tent of the pixel's
    ///   neighbours on its surface, weighted by their unshadowed light.
    /// - "shadow/lamp spread": the filter's share over 5 × 5 taps 4 pixels apart with the same
    ///   weights (an à-trous step), every pixel the lamps light. Neighbouring 4 × 4 blocks take
    ///   different runs of the disc points in each frame, which it averages: with one run a frame,
    ///   a tube a few centimetres over a shelf of bottles got the same error at every pixel, and
    ///   the shelf flickered.
    ///
    /// `probes`: the probes the resolve lights with (their regions are the lamps' places).
    /// `street_restir`: ReSTIR DI runs ([`LampShadows::restir`]), so neither pass takes its lamps:
    /// the street lamps, or with [`MeshletRenderer::lamp_restir_from`] those past the nearest. `None`, and nothing declared, when `scene` lights no lamp in this frame or
    /// there is neither a ray query nor the rings' lamp atlas (D-108): no other image changes.
    #[allow(clippy::too_many_arguments)]
    pub fn lamp_shadows<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        scene: &MeshletScene,
        targets: DrawTargets,
        extent: vk::Extent2D,
        probes: Option<ProbeLight>,
        street_restir: bool,
    ) -> Option<ImageHandle> {
        // Through the atlas where the rings' mode has one (D-108), else the rays.
        let atlas = targets.rings.and_then(|r| r.atlas).zip(self.rings.as_ref());
        let [rays, filter, spread] = match (atlas, self.pipeline_lamp_shadows.as_ref()) {
            (Some((_, gpu)), _) => &gpu.lamp_passes,
            (None, Some(passes)) => passes,
            (None, None) => return None,
        };
        if scene.lamp_counts[slot.index].get()[0] == 0 {
            return None;
        }
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let image = |name: &'static str, format: vk::Format| TransientDesc {
            name,
            width: extent.width,
            height: extent.height,
            format,
            usage: vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        };
        let half4 = vk::Format::R16G16B16A16_SFLOAT;
        let ratio = graph.transient(image("lamp shadow ratio", half4));
        let surface = graph.transient(image("lamp shadow surface", half4));
        let normal = graph.transient(image("lamp shadow normal", vk::Format::R16G16_SFLOAT));
        let share = graph.transient(image("lamp share", half4));
        let spread_share = graph.transient(image("lamp share spread", half4));
        let frame = self.frame_buffers[slot.index].address();
        let push = move |vis_image: u32,
                         [ratio_image, surface_image, normal_image]: [u32; 3],
                         share_image: u32| {
            LampShadowPush {
                frame,
                probes: probes.map_or(0, |p| p.address),
                vis_image,
                ratio_image,
                surface_image,
                normal_image,
                share_image,
                width: extent.width,
                height: extent.height,
                skip_outside: u32::from(street_restir),
            }
        };
        let groups = (extent.width.div_ceil(8), extent.height.div_ceil(8));
        let mut builder = graph
            .pass("shadow/lamp rays")
            .image(targets.visibility, ImageAccess::Sampled(compute))
            .with(|b| match atlas {
                Some((image, _)) => b.image(image, ImageAccess::Sampled(compute)),
                None => b,
            })
            .image(ratio, ImageAccess::StorageWrite(compute))
            .image(surface, ImageAccess::StorageWrite(compute))
            .image(normal, ImageAccess::StorageWrite(compute))
            .buffer(targets.visible_list, BufferAccess::ShaderRead(compute))
            .buffer(targets.pages, BufferAccess::ShaderRead(compute))
            .buffer(targets.page_table, BufferAccess::ShaderRead(compute))
            .with(|b| MoversFrame::declare(targets.movers, b, compute, true));
        if let Some(p) = probes {
            builder = builder
                .buffer(p.data, BufferAccess::ShaderRead(compute))
                .buffer(p.region, BufferAccess::ShaderRead(compute))
                .with(|b| p.declare_tables(b, compute));
        }
        builder.run(move |resources, commands| {
            let written = [ratio, surface, normal].map(|i| resources.storage(i, 0).0);
            commands.bind_pipeline(rays);
            commands.push_constants(
                rays,
                &push(resources.sampled(targets.visibility).0, written, u32::MAX),
            );
            commands.dispatch(groups.0, groups.1, 1);
            Ok(())
        });
        graph
            .pass("shadow/lamp filter")
            .image(ratio, ImageAccess::Sampled(compute))
            .image(surface, ImageAccess::Sampled(compute))
            .image(normal, ImageAccess::Sampled(compute))
            .image(share, ImageAccess::StorageWrite(compute))
            .run(move |resources, commands| {
                let read = [ratio, surface, normal].map(|i| resources.sampled(i).0);
                commands.bind_pipeline(filter);
                commands
                    .push_constants(filter, &push(u32::MAX, read, resources.storage(share, 0).0));
                commands.dispatch(groups.0, groups.1, 1);
                Ok(())
            });
        graph
            .pass("shadow/lamp spread")
            .image(share, ImageAccess::Sampled(compute))
            .image(surface, ImageAccess::Sampled(compute))
            .image(normal, ImageAccess::Sampled(compute))
            .image(spread_share, ImageAccess::StorageWrite(compute))
            .run(move |resources, commands| {
                let read = [share, surface, normal].map(|i| resources.sampled(i).0);
                commands.bind_pipeline(spread);
                commands.push_constants(
                    spread,
                    &push(u32::MAX, read, resources.storage(spread_share, 0).0),
                );
                commands.dispatch(groups.0, groups.1, 1);
                Ok(())
            });
        Some(spread_share)
    }

    /// Declares the passes that shade the visibility buffer once per pixel into `color` (a
    /// storage-capable colour image of `extent`, at most the renderer's size), one per
    /// material class. The standard pass covers the target: it shades the standard pixels,
    /// writes `background` (its alpha at least 0) into empty ones (or leaves them for a later
    /// pass, the sky, when `None`) and lists the 8×8 tiles that show each other class; each
    /// other class then shades its pixels in its tiles. A pixel's triangle is fetched, its
    /// attributes reconstructed at the pixel centre from analytic barycentrics, and lit with the
    /// instance's row of the material table. Under `ambient.sky` (issue #47), a surface takes
    /// the sky's irradiance for its normal besides the sun, scaled by `ambient.occlusion`
    /// (issue #48); without a sky, space's constant fill.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        targets: DrawTargets,
        color: ImageHandle,
        extent: vk::Extent2D,
        background: Option<[f32; 4]>,
        ambient: AmbientLight,
    ) {
        let view = ResolveView {
            frame: self.frame_buffers[slot.index].address(),
            tiles: &self.shading_tiles,
            camera: true,
            imported: None,
            atlas: None,
            cube_light: None,
            height_light: self
                .height_light_frame
                .take()
                .filter(|_| ambient.sky.is_some() && ambient.probes.is_none()),
        };
        self.resolve_view(
            graph, slot, view, targets, color, extent, background, ambient,
        );
    }

    /// [`Self::resolve`] for the view `view` names: the camera's, or a reflection cube's face.
    #[allow(clippy::too_many_arguments)]
    fn resolve_view<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        view: ResolveView<'f>,
        targets: DrawTargets,
        color: ImageHandle,
        extent: vk::Extent2D,
        background: Option<[f32; 4]>,
        ambient: AmbientLight,
    ) {
        let hasher = self.resolve_hasher.as_ref().filter(|_| view.camera);
        debug_assert!(!view.camera || tile_count(extent) <= tile_count(self.extent));
        debug_assert!(
            background.is_none_or(|b| b[3] >= 0.0),
            "a background's alpha is ≥ 0"
        );
        if let Some(h) = hasher {
            self.hash_resolve_inputs(h, graph, slot, &targets, &ambient);
        }
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let [tiles_buffer, args_buffer]: &'f [GraphBuffer; 2] = view.tiles;
        let [tiles, args] = view.imported.unwrap_or_else(|| {
            [
                graph.import_buffer(tiles_buffer),
                graph.import_buffer(args_buffer),
            ]
        });
        // The mirror rays' requests (issue #52): the resolve writes them for the smooth rows, the
        // reflection pass reads them. Only under a sky, on devices with ray queries or with the
        // screen's reflections on (D-108). Twice the frame's height: each pixel's direction and
        // weight, and below them their colour (a metal's tint, which a smooth gold ball's
        // reflection lost).
        let screen = self
            .screen_reflections
            .as_ref()
            .filter(|_| self.reflections_on_screen && ambient.sky.is_some() && view.camera);
        let reflections = match screen {
            Some(gpu) => Some(&gpu.reflections),
            None => self
                .pipeline_reflections
                .as_ref()
                .filter(|_| ambient.sky.is_some() && view.camera),
        };
        let request = reflections.map(|_| {
            graph.transient(TransientDesc {
                name: "mirror ray requests",
                width: extent.width,
                height: 2 * extent.height,
                format: vk::Format::R16G16B16A16_SFLOAT,
                usage: vk::ImageUsageFlags::STORAGE,
                aspect: vk::ImageAspectFlags::COLOR,
                mip_levels: 1,
            })
        });
        let frame_address = view.frame;
        // The light of a room's cube (D-108): a face's reads the level no face writes.
        let camera_cubes = self.cube_atlas.get().filter(|_| view.camera);
        let face_cubes = view.cube_light;
        let push = move |resources: &forge_gpu::Resources<'_>| ResolvePush {
            frame: frame_address,
            tiles: tiles_buffer.address(),
            class_args: args_buffer.address(),
            vis_image: resources.sampled(targets.visibility).0,
            color_image: resources.storage(color, 0).0,
            width: extent.width,
            height: extent.height,
            lamp_share: ambient
                .lamp_shadows
                .code(|image| resources.sampled(image).0),
            diffuse_bounce: ambient
                .diffuse_bounce
                .map_or(u32::MAX, |image| resources.sampled(image).0),
            background: background.unwrap_or([0.0, 0.0, 0.0, -1.0]),
            sky: ambient.sky.map_or(0, |s| s.address),
            ao_image: ambient
                .occlusion
                .map_or(u32::MAX, |ao| resources.sampled(ao).0),
            request_image: request.map_or(u32::MAX, |r| resources.storage(r, 0).0),
            probes: ambient.sky.and(ambient.probes).map_or(0, |p| p.address),
            shore: ambient.wet_ground.map_or(0, |g| g.address),
            cloud_frame: ambient.clouds.map_or([0.0; 4], |c| c.frame),
            cloud_shadow: ambient
                .clouds
                .map_or(u32::MAX, |c| resources.sampled(c.image).0),
            sun_shadow: ambient
                .sun_shadow
                .map_or(u32::MAX, |image| resources.sampled(image).0),
            reflection_history: ambient.reflection_history.map_or(0, |h| h.address),
        };

        // Every class starts with no tiles and a dispatch TILE_GROUPS_X wide, 0 rows deep.
        graph
            .pass("shading/standard")
            .buffer(args, BufferAccess::TransferDst)
            .run(move |_, commands| {
                for class in 0..TILE_LISTS as u64 {
                    commands.fill_buffer(args_buffer, class * 16, 4, TILE_GROUPS_X);
                    commands.fill_buffer(args_buffer, class * 16 + 4, 4, 0);
                    commands.fill_buffer(args_buffer, class * 16 + 8, 4, 1);
                    commands.fill_buffer(args_buffer, class * 16 + 12, 4, 0);
                }
                Ok(())
            });
        let standard = &self.pipeline_resolve[ShadingClass::Standard.index() as usize];
        let mut builder = graph
            .pass("shading/standard")
            .image(targets.visibility, ImageAccess::Sampled(compute))
            .image(color, ImageAccess::StorageWrite(compute))
            .buffer(targets.visible_list, BufferAccess::ShaderRead(compute))
            .buffer(targets.pages, BufferAccess::ShaderRead(compute))
            .buffer(targets.page_table, BufferAccess::ShaderRead(compute))
            .with(|b| MoversFrame::declare(targets.movers, b, compute, true))
            .with(|b| match view.atlas {
                Some(atlas) => b.image(atlas, ImageAccess::Sampled(compute)),
                None => b,
            })
            .with(|b| reads_cubes(b, camera_cubes, face_cubes))
            .with(|b| reads_height_light(b, view.height_light))
            .buffer(tiles, BufferAccess::ShaderWrite(compute))
            .buffer(args, BufferAccess::ShaderReadWrite(compute));
        if let Some(sky) = ambient.sky {
            builder = builder
                .buffer(sky.buffer, BufferAccess::ShaderRead(compute))
                .image(sky.table, ImageAccess::Sampled(compute));
        }
        if let Some(r) = request {
            builder = builder.image(r, ImageAccess::StorageWrite(compute));
        }
        if let Some(ao) = ambient.occlusion {
            builder = builder.image(ao, ImageAccess::Sampled(compute));
        }
        if let Some(clouds) = ambient.clouds {
            builder = builder.image(clouds.image, ImageAccess::Sampled(compute));
        }
        if let Some(shadow) = ambient.sun_shadow {
            builder = builder.image(shadow, ImageAccess::Sampled(compute));
        }
        if let Some(bounce) = ambient.diffuse_bounce {
            builder = builder.image(bounce, ImageAccess::Sampled(compute));
        }
        for image in ambient.lamp_shadows.images() {
            builder = builder.image(image, ImageAccess::Sampled(compute));
        }
        if let Some(g) = ambient.wet_ground {
            builder = g.images().fold(builder, |b, image| {
                b.image(image, ImageAccess::Sampled(compute))
            });
        }
        if let Some(p) = ambient.sky.and(ambient.probes) {
            builder = builder
                .buffer(p.data, BufferAccess::ShaderRead(compute))
                .buffer(p.region, BufferAccess::ShaderRead(compute))
                .with(|b| p.declare_tables(b, compute))
                .image(p.irradiance, ImageAccess::Sampled(compute))
                .image(p.distance, ImageAccess::Sampled(compute));
        }
        builder.run(move |resources, commands| {
            commands.bind_pipeline(standard);
            commands.push_constants(standard, &push(resources));
            commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
            Ok(())
        });
        let hash = |graph: &mut FrameGraph<'f>| {
            if let Some(h) = hasher {
                h.add(graph, color, crate::debug_hash::HashKind::Float4, extent);
            }
        };
        hash(graph);
        if let Some(h) = hasher {
            h.add_tiles(graph, color, extent);
        }
        for class in &ShadingClass::ALL[1..] {
            let pipeline = &self.pipeline_resolve[class.index() as usize];
            let offset = u64::from(class.index()) * 16;
            let mut builder = graph
                .pass(match class {
                    ShadingClass::Standard => "shading/standard",
                    ShadingClass::Ice => "shading/ice",
                    ShadingClass::Layered => "shading/layered",
                    ShadingClass::Jelly => "shading/jelly",
                })
                .image(targets.visibility, ImageAccess::Sampled(compute))
                .image(color, ImageAccess::StorageWrite(compute))
                .buffer(targets.visible_list, BufferAccess::ShaderRead(compute))
                .buffer(targets.pages, BufferAccess::ShaderRead(compute))
                .buffer(targets.page_table, BufferAccess::ShaderRead(compute))
                .with(|b| MoversFrame::declare(targets.movers, b, compute, true))
                .with(|b| match view.atlas {
                    Some(atlas) => b.image(atlas, ImageAccess::Sampled(compute)),
                    None => b,
                })
                .with(|b| reads_cubes(b, camera_cubes, face_cubes))
                .with(|b| reads_height_light(b, view.height_light))
                .buffer(tiles, BufferAccess::ShaderRead(compute))
                .buffer(args, BufferAccess::IndirectArgsAndShaderRead(compute));
            if let Some(sky) = ambient.sky {
                builder = builder
                    .buffer(sky.buffer, BufferAccess::ShaderRead(compute))
                    .image(sky.table, ImageAccess::Sampled(compute));
            }
            if let Some(r) = request {
                builder = builder.image(r, ImageAccess::StorageWrite(compute));
            }
            if let Some(ao) = ambient.occlusion {
                builder = builder.image(ao, ImageAccess::Sampled(compute));
            }
            if let Some(clouds) = ambient.clouds {
                builder = builder.image(clouds.image, ImageAccess::Sampled(compute));
            }
            if let Some(shadow) = ambient.sun_shadow {
                builder = builder.image(shadow, ImageAccess::Sampled(compute));
            }
            if let Some(bounce) = ambient.diffuse_bounce {
                builder = builder.image(bounce, ImageAccess::Sampled(compute));
            }
            for image in ambient.lamp_shadows.images() {
                builder = builder.image(image, ImageAccess::Sampled(compute));
            }
            if let Some(h) = ambient.reflection_history {
                builder = builder
                    .image(h.previous, ImageAccess::Sampled(compute))
                    .image(h.next, ImageAccess::StorageWrite(compute));
            }
            if let Some(g) = ambient.wet_ground {
                builder = g.images().fold(builder, |b, image| {
                    b.image(image, ImageAccess::Sampled(compute))
                });
            }
            if let Some(p) = ambient.sky.and(ambient.probes) {
                builder = builder
                    .buffer(p.data, BufferAccess::ShaderRead(compute))
                    .buffer(p.region, BufferAccess::ShaderRead(compute))
                    .with(|b| p.declare_tables(b, compute))
                    .image(p.irradiance, ImageAccess::Sampled(compute))
                    .image(p.distance, ImageAccess::Sampled(compute));
            }
            builder.run(move |resources, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(pipeline, &push(resources));
                commands.dispatch_indirect(args_buffer, offset);
                Ok(())
            });
            hash(graph);
        }
        // The mirror rays over the tiles holding smooth rows (issue #52).
        if let (Some(pipeline), Some(request), Some(sky)) = (reflections, request, ambient.sky) {
            let pyramids = screen
                .map(|gpu| self.reflection_pyramids(graph, gpu, targets.depth, color, extent));
            let screen_settings = [self.screen_steps as f32, self.screen_thickness, 0.0, 0.0];
            // It reads back the colour the class passes wrote, behind a full barrier (#349).
            let mut builder = graph
                .pass("shading/reflections")
                .full_barrier()
                .with(|b| match pyramids {
                    Some([depth, colour]) => b
                        .image(depth, ImageAccess::Sampled(compute))
                        .image(colour, ImageAccess::Sampled(compute)),
                    None => b,
                })
                .with(
                    |b| match self.cube_atlas.get().filter(|_| screen.is_some()) {
                        Some(atlas) => b.image(atlas, ImageAccess::Sampled(compute)),
                        None => b,
                    },
                )
                .image(targets.visibility, ImageAccess::Sampled(compute))
                .image(color, ImageAccess::StorageReadWrite(compute))
                .image(request, ImageAccess::StorageRead(compute))
                .buffer(targets.visible_list, BufferAccess::ShaderRead(compute))
                .buffer(targets.pages, BufferAccess::ShaderRead(compute))
                .buffer(targets.page_table, BufferAccess::ShaderRead(compute))
                .with(|b| MoversFrame::declare(targets.movers, b, compute, true))
                .buffer(tiles, BufferAccess::ShaderRead(compute))
                .buffer(args, BufferAccess::IndirectArgsAndShaderRead(compute))
                .buffer(sky.buffer, BufferAccess::ShaderRead(compute))
                .image(sky.table, ImageAccess::Sampled(compute));
            // A ray that meets nothing takes the clouds the frame shows (`seen_clouds`).
            for image in sky.seen_clouds.into_iter().flatten() {
                builder = builder.image(image, ImageAccess::Sampled(compute));
            }
            if let Some(ao) = ambient.occlusion {
                builder = builder.image(ao, ImageAccess::Sampled(compute));
            }
            if let Some(clouds) = ambient.clouds {
                builder = builder.image(clouds.image, ImageAccess::Sampled(compute));
            }
            if let Some(shadow) = ambient.sun_shadow {
                builder = builder.image(shadow, ImageAccess::Sampled(compute));
            }
            if let Some(bounce) = ambient.diffuse_bounce {
                builder = builder.image(bounce, ImageAccess::Sampled(compute));
            }
            for image in ambient.lamp_shadows.images() {
                builder = builder.image(image, ImageAccess::Sampled(compute));
            }
            if let Some(g) = ambient.wet_ground {
                builder = g.images().fold(builder, |b, image| {
                    b.image(image, ImageAccess::Sampled(compute))
                });
            }
            if let Some(p) = ambient.sky.and(ambient.probes) {
                builder = builder
                    .buffer(p.data, BufferAccess::ShaderRead(compute))
                    .buffer(p.region, BufferAccess::ShaderRead(compute))
                    .with(|b| p.declare_tables(b, compute))
                    .image(p.irradiance, ImageAccess::Sampled(compute))
                    .image(p.distance, ImageAccess::Sampled(compute));
            }
            // The rays' history (#176): `steadied_reflection` reads the last frame's and writes
            // this frame's, and `carry_reflection` carries a texel over (undeclared until #277).
            if let Some(h) = ambient.reflection_history {
                builder = builder
                    .image(h.previous, ImageAccess::Sampled(compute))
                    .image(h.next, ImageAccess::StorageWrite(compute));
            }
            // The motion vectors moved towards the reflections' virtual points (`r.reflections.motion`):
            // their index in the ambient occlusion's slot, which this pass never reads.
            let motion = ambient.reflection_history.and_then(|h| h.motion);
            if let Some(m) = motion {
                builder = builder.image(m, ImageAccess::StorageReadWrite(compute));
            }
            // The frame's depth for those vectors (`nearer_beside`: a mirror's pixel beside
            // something nearer keeps its own), in the sun's shadow's slot, which the traced pass
            // never reads; the screen's pass has its depth pyramid there.
            let depth = targets.depth;
            if pyramids.is_none() && motion.is_some() {
                builder = builder.image(depth, ImageAccess::Sampled(compute));
            }
            builder.run(move |resources, commands| {
                commands.bind_pipeline(pipeline);
                let push = ResolvePush {
                    ao_image: motion.map_or(u32::MAX, |m| resources.storage(m, 0).0),
                    ..push(resources)
                };
                // The screen's pass takes no shadow and no bounce: their slots carry its pyramids
                // and the background its settings (`screen_reflection`).
                let push = match pyramids {
                    Some([depth, colour]) => ResolvePush {
                        sun_shadow: resources.sampled(depth).0,
                        diffuse_bounce: resources.sampled(colour).0,
                        background: screen_settings,
                        ..push
                    },
                    None if motion.is_some() => ResolvePush {
                        sun_shadow: resources.sampled(depth).0,
                        ..push
                    },
                    None => push,
                };
                commands.push_constants(pipeline, &push);
                commands.dispatch_indirect(args_buffer, REFLECTION_LIST * 16);
                Ok(())
            });
        }
        hash(graph);
        if let Some(h) = hasher {
            h.finish(graph);
        }
        if let Some(feedback) = self.texture_feedback.as_ref().filter(|_| view.camera) {
            feedback.record(graph, slot, frame_address, targets.visibility, extent);
        }
        if let Some(picker) = self.picker.as_ref().filter(|_| view.camera) {
            picker.record(graph, slot, frame_address, targets.visibility, extent);
        }
    }

    /// `FORGE_HASH_RESOLVE` (#277): starts the frame's resolve hashes and hashes what the shading
    /// reads besides the images the demos hash (`FORGE_HASH_IMAGES`): the visible list, the pages
    /// and their table, the sky's light and its table, the probes' data and regions, the instance
    /// table and the clouds' shadow; logs the hashes of the frame that last used `slot`, and
    /// appends its tile hashes to `FORGE_HASH_TILES`.
    fn hash_resolve_inputs<'f>(
        &'f self,
        h: &'f crate::debug_hash::ImageHasher,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        targets: &DrawTargets,
        ambient: &AmbientLight,
    ) {
        use crate::debug_hash::HashKind;
        let hashes = h.take(slot);
        if !hashes.is_empty() {
            tracing::info!(?hashes, "resolve hashes");
        }
        let tiles = h.take_tiles(slot);
        if let Some(path) = std::env::var_os("FORGE_HASH_TILES")
            && !tiles.is_empty()
        {
            use std::io::Write;
            let written = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .and_then(|mut file| file.write_all(bytemuck::cast_slice(&tiles)));
            if let Err(e) = written {
                tracing::warn!("FORGE_HASH_TILES: {e}");
            }
        }
        h.begin(graph, slot);
        h.add_buffer(graph, targets.visible_list, None);
        h.add_buffer(graph, targets.pages, None);
        h.add_buffer(graph, targets.page_table, None);
        if let Some(sky) = ambient.sky {
            let [width, height] = crate::sky::SKY_VIEW_SIZE;
            h.add_buffer(graph, sky.buffer, None);
            h.add(
                graph,
                sky.table,
                HashKind::Float4,
                vk::Extent2D { width, height },
            );
        }
        if let Some(p) = ambient.probes {
            h.add_buffer(graph, p.data, None);
            h.add_buffer(graph, p.region, None);
            // The rays the probes traced this frame (#439): whether two runs part in the rays or
            // in the blend that follows them.
            h.add_buffer(graph, p.rays, None);
            // The far rooms' shares (#356), which the resolve's light reads.
            if let Some(far) = p.far {
                h.add_buffer(graph, far, None);
            }
        }
        if let Some(m) = targets.movers {
            h.add_buffer(graph, m.instances, None);
        }
        if let Some(c) = ambient.clouds {
            let texels = crate::clouds::SHADOW_TEXELS;
            let size = vk::Extent2D {
                width: texels,
                height: texels,
            };
            h.add(graph, c.image, HashKind::Depth, size);
        }
    }

    /// Traces the rays a pass drawn after the resolve asked for (`label`; the sea's surface,
    /// issue #105) against the scene, into `color`:
    /// - the mirror rays add what they meet in place of the sky the pass reflected, lit as the
    ///   glass's rays' hits are (the sun through a shadow ray, the sky's irradiance or the
    ///   probes'), with the reflection flags on (F, Y);
    /// - the shadow rays take the sun's share away where the scene stands between the pixel and
    ///   the sun, with the shadows' flag on (J).
    ///
    /// Only under a sky and on devices with ray queries; otherwise the pass keeps the sky it
    /// reflected and the sun everywhere.
    #[allow(clippy::too_many_arguments)]
    pub fn trace_requested<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        label: &'static str,
        slot: FrameSlot,
        requests: RayRequests,
        color: ImageHandle,
        extent: vk::Extent2D,
        ambient: AmbientLight,
    ) {
        let (Some(pipeline), Some(sky)) = (self.pipeline_requested.as_ref(), ambient.sky) else {
            return;
        };
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let frame = self.frame_buffers[slot.index].address();
        let inverse = requests.view_proj.inverse().to_cols_array();
        let probes = ambient.probes;
        let mut builder = graph
            .pass(label)
            .image(requests.mirror, ImageAccess::Sampled(compute))
            .image(requests.sun, ImageAccess::Sampled(compute))
            .image(requests.depth, ImageAccess::Sampled(compute))
            .image(color, ImageAccess::StorageReadWrite(compute))
            .buffer(sky.buffer, BufferAccess::ShaderRead(compute))
            .image(sky.table, ImageAccess::Sampled(compute))
            .with(|b| MoversFrame::declare(ambient.movers, b, compute, true));
        if let Some(p) = probes {
            builder = builder
                .buffer(p.data, BufferAccess::ShaderRead(compute))
                .buffer(p.region, BufferAccess::ShaderRead(compute))
                .with(|b| p.declare_tables(b, compute))
                .image(p.irradiance, ImageAccess::Sampled(compute))
                .image(p.distance, ImageAccess::Sampled(compute));
        }
        builder.run(move |resources, commands| {
            commands.bind_pipeline(pipeline);
            commands.push_constants(
                pipeline,
                &RequestedRaysPush {
                    inv_view_proj: inverse,
                    frame,
                    sky: sky.address,
                    probes: probes.map_or(0, |p| p.address),
                    mirror_image: resources.sampled(requests.mirror).0,
                    sun_image: resources.sampled(requests.sun).0,
                    depth_image: resources.sampled(requests.depth).0,
                    color_image: resources.storage(color, 0).0,
                    width: extent.width,
                    height: extent.height,
                    probe_base: u32::from(requests.probe_base),
                    _pad: 0,
                },
            );
            commands.dispatch(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
            Ok(())
        });
    }

    /// One cluster cull over the work list: every work item's 32 clusters are culled and the
    /// survivors compacted into this pass's range of the visible-cluster list (and, on the
    /// fallback path, into indexed draws). The second pass also tests the depth pyramid.
    fn cull_pass<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        label: &'static str,
        pass: MeshPass,
        params: &DrawParams<'f>,
        slot: FrameSlot,
    ) {
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let pipeline = if params.scene.streamer.is_some() {
            &self.pipeline_cluster_cull_streamed
        } else {
            &self.pipeline_cluster_cull
        };
        let grid: &'f GraphBuffer = &params.scene.indirect[slot.index];
        let MeshPass {
            io,
            frame_address,
            second,
            lists_rejects,
            ..
        } = pass;
        // Pass 1 of two also writes how many clusters it leaves to pass 2, and pass 2's grid
        // (issue #92).
        let indirect = if lists_rejects {
            BufferAccess::IndirectArgsAndShaderReadWrite(compute)
        } else {
            BufferAccess::IndirectArgsAndShaderRead(compute)
        };
        let mut builder = graph
            .pass(label)
            .buffer(io.indirect, indirect)
            .buffer(io.work, BufferAccess::ShaderRead(compute))
            .buffer(io.roots, BufferAccess::ShaderRead(compute))
            .buffer_if(io.ladder, BufferAccess::ShaderRead(compute))
            .buffer(io.clusters, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.cluster_lookback, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.visible, BufferAccess::ShaderWrite(compute))
            .buffer(io.raster, BufferAccess::ShaderWrite(compute))
            .buffer(io.stats, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.page_table, BufferAccess::ShaderRead(compute))
            .buffer_if(io.instances, BufferAccess::ShaderRead(compute));
        if let Some(draws) = io.draws {
            builder = builder.buffer(draws, BufferAccess::ShaderWrite(compute));
        }
        if let Some(need) = io.need {
            builder = builder.buffer(need, BufferAccess::ShaderReadWrite(compute));
        }
        if lists_rejects {
            builder = builder.buffer(io.rejects, BufferAccess::ShaderWrite(compute));
        } else if second {
            builder = builder.buffer(io.rejects, BufferAccess::ShaderRead(compute));
        }
        // Pass 1 tests the previous pyramid; pass 2 that one too (to skip what pass 1 drew,
        // when pass 1's rejects did not fit, issue #92) and this frame's.
        if let Some(prev) = io.hzb_prev {
            builder = builder.image(prev, ImageAccess::Sampled(compute));
        }
        if second && io.hzb_prev != Some(io.hzb) {
            builder = builder.image(io.hzb, ImageAccess::Sampled(compute));
        }
        // Pass 2 reads its own grid: segment 1 plus what instance cull 2 appended.
        let grid_offset = if second { INDIRECT_PASS2_BYTES } else { 0 };
        builder.run(move |_, commands| {
            commands.bind_pipeline(pipeline);
            commands.push_constants(pipeline, &self.push(frame_address));
            commands.dispatch_indirect(grid, grid_offset);
            Ok(())
        });
    }

    /// Instance cull 2 (issue #38): after pass 1 and the pyramid it builds, the instances
    /// instance cull 1 deferred (those the previous frame's pyramid hid) face this frame's.
    /// The work of those it lets through goes after pass 1's in the work lists (segment 2),
    /// and pass 2's grid covers both. `frame_address` is pass 2's frame block.
    /// With `cells`, cell cull 2 goes first: the cells cell cull 1 deferred face this frame's
    /// pyramid, and the instances of those it lets through join instance cull 2's list.
    fn deferred_cull_pass<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        io: MeshPassIo,
        frame_address: u64,
        slot: FrameSlot,
        scene: &'f MeshletScene,
        cells: bool,
    ) {
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let pipeline = &self.pipeline_cull_deferred;
        if cells {
            let pipeline = &self.pipeline_cell_cull_deferred;
            let cell_list: &'f GraphBuffer = &scene.cell_lists[slot.index];
            graph
                .pass("geometry/cell cull 2 (occlusion)")
                .buffer(
                    io.cell_list,
                    BufferAccess::IndirectArgsAndShaderRead(compute),
                )
                .buffer(io.deferred, BufferAccess::ShaderReadWrite(compute))
                .buffer(io.lookback, BufferAccess::ShaderReadWrite(compute))
                .buffer_if(io.cells, BufferAccess::ShaderRead(compute))
                .buffer_if(io.instances, BufferAccess::ShaderRead(compute))
                .image(io.hzb, ImageAccess::Sampled(compute))
                .run(move |_, commands| {
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(pipeline, &self.push(frame_address));
                    commands.dispatch_indirect(cell_list, CELL_GRID2_BYTES);
                    Ok(())
                });
        }
        graph
            .pass("geometry/instance cull 2 (occlusion)")
            .buffer(
                io.deferred,
                BufferAccess::IndirectArgsAndShaderRead(compute),
            )
            .buffer(io.indirect, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.work, BufferAccess::ShaderWrite(compute))
            .buffer(io.roots, BufferAccess::ShaderWrite(compute))
            .buffer_if(io.ladder, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.lookback, BufferAccess::ShaderReadWrite(compute))
            .buffer(io.stats, BufferAccess::ShaderReadWrite(compute))
            .buffer_if(io.instances, BufferAccess::ShaderRead(compute))
            .image(io.hzb, ImageAccess::Sampled(compute))
            .run(move |resources, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(pipeline, &self.push(frame_address));
                commands.dispatch_indirect(resources.buffer(io.deferred), 0);
                Ok(())
            });
    }

    /// Once the last cull has counted: copies the frame's counters into this slot's readback
    /// and hands them to the host, where [`MeshletRenderer::begin_frame`] reads them when the
    /// slot comes back. Under the last cull's label (the copy is part of its cost).
    fn stats_readback_passes<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        label: &'static str,
        io: MeshPassIo,
        slot: FrameSlot,
    ) {
        let (stats, readback) = (&self.stats, &self.stats_readback[slot.index]);
        graph
            .pass(label)
            .buffer(io.stats, BufferAccess::TransferSrc)
            .buffer(io.stats_readback, BufferAccess::TransferDst)
            .run(move |_, commands| {
                commands.copy_buffer(stats, readback, STATS_BYTES);
                Ok(())
            });
        graph
            .pass(label)
            .buffer(io.stats_readback, BufferAccess::HostRead)
            .run(|_, _| Ok(()));
    }

    /// The hardware draw of the clusters a cull pass listed for it: a mesh workgroup per
    /// cluster, or on the fallback path an indexed draw per cluster through one
    /// `vkCmdDrawIndexedIndirectCount`, in list order (the ids grow with the draw order).
    /// The first pass clears the visibility buffer and the depth, the second loads them.
    fn draw_pass<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        label: &'static str,
        pass: MeshPass,
        params: &DrawParams<'f>,
        slot: FrameSlot,
    ) {
        use vk::PipelineStageFlags2 as S;
        let pipeline = if params.wireframe {
            &self.pipeline_wire
        } else {
            &self.pipeline_solid
        };
        let clusters: &'f GraphBuffer = &params.scene.clusters[slot.index];
        let triangles: &'f Buffer = &params.scene.pool;
        let capacity = self.visible_target;
        let extent = params.extent;
        let push = self.push(pass.frame_address);
        // The cut-out clusters' draw (#171), when the scene has any: their fragments read the
        // visible list and the instances too.
        let cutouts = params
            .scene
            .cutout_raster()
            .then_some(&self.pipeline_cutouts);
        let fragment = if cutouts.is_some() {
            S::FRAGMENT_SHADER
        } else {
            S::NONE
        };
        let MeshPass {
            io,
            args_offset,
            second,
            ..
        } = pass;
        let mut builder = graph.pass(label);
        builder = match io.draws {
            None => builder
                .buffer(
                    io.clusters,
                    BufferAccess::IndirectArgsAndShaderRead(S::MESH_SHADER_EXT),
                )
                .buffer(io.raster, BufferAccess::ShaderRead(S::MESH_SHADER_EXT))
                .buffer(
                    io.visible,
                    BufferAccess::ShaderRead(S::MESH_SHADER_EXT | fragment),
                )
                .buffer(io.pool, BufferAccess::ShaderRead(S::MESH_SHADER_EXT))
                .buffer(io.page_table, BufferAccess::ShaderRead(S::MESH_SHADER_EXT))
                .buffer_if(
                    io.instances,
                    BufferAccess::ShaderRead(S::MESH_SHADER_EXT | fragment),
                ),
            // The fallback's draws carry the pool offsets: no page-table read.
            Some(draws) => builder
                .buffer(io.clusters, BufferAccess::IndirectArgs)
                .buffer(draws, BufferAccess::IndirectArgs)
                .buffer(
                    io.visible,
                    BufferAccess::ShaderRead(S::VERTEX_SHADER | fragment),
                )
                .buffer(io.pool, BufferAccess::IndexAndShaderRead(S::VERTEX_SHADER))
                .buffer_if(
                    io.instances,
                    BufferAccess::ShaderRead(S::VERTEX_SHADER | fragment),
                ),
        };
        builder
            // The cut-outs' fragments dither the ladders' crossings (D-075).
            .buffer_if(
                io.ladder.filter(|_| cutouts.is_some()),
                BufferAccess::ShaderRead(S::FRAGMENT_SHADER),
            )
            .image(io.visibility, ImageAccess::ColorAttachment)
            .image(io.depth, ImageAccess::DepthAttachment)
            .run(move |resources, commands| {
                let load = if second {
                    vk::AttachmentLoadOp::LOAD
                } else {
                    vk::AttachmentLoadOp::CLEAR
                };
                let color = [vk::RenderingAttachmentInfo::default()
                    .image_view(resources.view(io.visibility))
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(load)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(vk::ClearValue {
                        color: vk::ClearColorValue {
                            uint32: [crate::visibility::EMPTY; 4],
                        },
                    })];
                let depth = vk::RenderingAttachmentInfo::default()
                    .image_view(resources.view(io.depth))
                    .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .load_op(load)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(vk::ClearValue {
                        depth_stencil: vk::ClearDepthStencilValue {
                            depth: 0.0,
                            stencil: 0,
                        },
                    });
                let info = vk::RenderingInfo::default()
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D::default(),
                        extent,
                    })
                    .layer_count(1)
                    .color_attachments(&color)
                    .depth_attachment(&depth);
                commands.begin_rendering(&info);
                commands.set_viewport_full(extent);
                let mut result = Ok(());
                // The clusters, then the cut-out ones from their own list (#265): its grid
                // after the merge's draw, its fallback draws after the others' capacity.
                let lists = std::iter::once((pipeline, 0)).chain(cutouts.map(|p| (p, 1)));
                for (pipeline, list) in lists {
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(pipeline, &push);
                    let grid = args_offset + list * CLUSTER_ARGS_CUTOUT_BYTES;
                    result = result.and(match io.draws {
                        None => commands.draw_mesh_tasks_indirect(clusters, grid),
                        Some(draws) => {
                            let draws = resources.buffer(draws);
                            commands.bind_index_buffer(triangles, 0, vk::IndexType::UINT8_KHR);
                            commands.draw_indexed_indirect_count(
                                draws,
                                list * u64::from(capacity) * u64::from(DRAW_COMMAND_BYTES),
                                clusters,
                                grid + 12,
                                capacity,
                                DRAW_COMMAND_BYTES,
                            );
                            Ok(())
                        }
                    });
                }
                commands.end_rendering();
                result
            });
    }

    /// The software raster of the clusters a cull pass listed for it, after the hardware
    /// draw of the same pass: a compute workgroup per cluster, a thread per vertex then per
    /// triangle, keeping in the 64-bit samples only what beats the hardware's pixel; then the
    /// merge of those samples into the visibility buffer and the depth.
    fn software_passes<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        label: &'static str,
        pass: MeshPass,
        params: &DrawParams<'f>,
        slot: FrameSlot,
    ) {
        use vk::PipelineStageFlags2 as S;
        let (Some(raster), Some(merge), Some(vis64)) = (
            &self.pipeline_sw_raster,
            &self.pipeline_merge,
            pass.io.vis64,
        ) else {
            return;
        };
        let clusters: &'f GraphBuffer = &params.scene.clusters[slot.index];
        let extent = params.extent;
        let push = self.push(pass.frame_address);
        let MeshPass {
            io, args_offset, ..
        } = pass;
        graph
            .pass(label)
            .buffer(
                io.clusters,
                BufferAccess::IndirectArgsAndShaderRead(S::COMPUTE_SHADER),
            )
            .buffer(io.raster, BufferAccess::ShaderRead(S::COMPUTE_SHADER))
            .buffer(io.visible, BufferAccess::ShaderRead(S::COMPUTE_SHADER))
            .buffer(io.pool, BufferAccess::ShaderRead(S::COMPUTE_SHADER))
            .buffer(io.page_table, BufferAccess::ShaderRead(S::COMPUTE_SHADER))
            .buffer_if(io.instances, BufferAccess::ShaderRead(S::COMPUTE_SHADER))
            .image(io.depth, ImageAccess::Sampled(S::COMPUTE_SHADER))
            .image(io.visibility, ImageAccess::Sampled(S::COMPUTE_SHADER))
            .buffer(vis64, BufferAccess::ShaderReadWrite(S::COMPUTE_SHADER))
            .run(move |resources, commands| {
                commands.bind_pipeline(raster);
                commands.push_constants(
                    raster,
                    &Push {
                        depth_image: resources.sampled(io.depth).0,
                        vis_image: resources.sampled(io.visibility).0,
                        ..push
                    },
                );
                commands.dispatch_indirect(clusters, args_offset + 16);
                Ok(())
            });
        graph
            .pass("geometry/software raster merge")
            .buffer(
                io.clusters,
                BufferAccess::IndirectArgsAndShaderRead(S::VERTEX_SHADER),
            )
            .buffer(io.raster, BufferAccess::ShaderRead(S::VERTEX_SHADER))
            .buffer(io.visible, BufferAccess::ShaderRead(S::VERTEX_SHADER))
            .buffer(vis64, BufferAccess::ShaderReadWrite(S::FRAGMENT_SHADER))
            .image(io.visibility, ImageAccess::ColorAttachment)
            .image(io.depth, ImageAccess::DepthAttachment)
            .run(move |resources, commands| {
                let color = [vk::RenderingAttachmentInfo::default()
                    .image_view(resources.view(io.visibility))
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::LOAD)
                    .store_op(vk::AttachmentStoreOp::STORE)];
                let depth = vk::RenderingAttachmentInfo::default()
                    .image_view(resources.view(io.depth))
                    .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::LOAD)
                    .store_op(vk::AttachmentStoreOp::STORE);
                let info = vk::RenderingInfo::default()
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D::default(),
                        extent,
                    })
                    .layer_count(1)
                    .color_attachments(&color)
                    .depth_attachment(&depth);
                commands.begin_rendering(&info);
                commands.bind_pipeline(merge);
                commands.set_viewport_full(extent);
                commands.push_constants(merge, &push);
                commands.draw_indirect(clusters, args_offset + 32);
                commands.end_rendering();
                Ok(())
            });
    }

    /// Builds the depth pyramid `hzb` (`io.hzb` in the graph) level by level: level 0 from
    /// the depth buffer, each next level from the previous one (one pass per level, one
    /// profiler zone for all).
    fn pyramid_passes<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        io: MeshPassIo,
        hzb: &'f GraphImage,
    ) {
        use vk::PipelineStageFlags2 as S;
        let pipeline = &self.pipeline_hzb;
        for level in 0..hzb.mip_levels() {
            let dst = hzb.mip_extent(level);
            let pass = graph.pass("geometry/depth pyramid");
            let pass = if level == 0 {
                pass.image(io.depth, ImageAccess::Sampled(S::COMPUTE_SHADER))
            } else {
                pass.image_mip(io.hzb, level - 1, ImageAccess::Sampled(S::COMPUTE_SHADER))
            };
            pass.image_mip(io.hzb, level, ImageAccess::StorageWrite(S::COMPUTE_SHADER))
                .run(move |resources, commands| {
                    let (src_image, src_level) = if level == 0 {
                        (resources.sampled(io.depth).0, 0)
                    } else {
                        (hzb.sampled().0, level - 1)
                    };
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(
                        pipeline,
                        &HzbPush {
                            src_image,
                            src_level,
                            dst_image: hzb.storage(level).0,
                            dst_width: dst.width,
                            dst_height: dst.height,
                            pad: [0; 3],
                        },
                    );
                    commands.dispatch(dst.width.div_ceil(8), dst.height.div_ceil(8), 1);
                    Ok(())
                });
        }
    }
}

/// One mesh pass to declare: its cull and its draw share these.
#[derive(Clone, Copy)]
struct MeshPass {
    io: MeshPassIo,
    /// This pass's frame block.
    frame_address: u64,
    /// Offset of this pass's hardware (x, y, 1, count) in the cluster arguments; its
    /// software raster's follow 16 bytes later, then its merge's `VkDrawIndirectCommand`.
    args_offset: u64,
    /// The second pass of the two-pass occlusion: tests the depth pyramid, loads the targets.
    second: bool,
    /// The first pass of the two: lists what it leaves to the second (issue #92).
    lists_rejects: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mover_runs_merge_where_they_touch() {
        assert_eq!(merge_runs(vec![]), vec![]);
        assert_eq!(
            merge_runs(vec![(10, 20), (0, 5), (5, 8), (15, 30), (40, 41)]),
            vec![(0, 8), (10, 30), (40, 41)]
        );
    }

    #[test]
    fn a_full_work_list_says_so_too() {
        let capped = FrameStats {
            visible_overflow: 1_500,
            work_overflow: 20_000,
            ..FrameStats::default()
        };
        assert_eq!(
            capped.overflow_note(),
            ", 2 k dropped (visible list full), 20 k work items or roots dropped (work list full)"
        );
    }

    #[test]
    fn a_capped_frame_says_how_much_it_dropped() {
        assert_eq!(FrameStats::default().overflow_note(), "");
        let capped = FrameStats {
            visible_overflow: 92_400,
            ..FrameStats::default()
        };
        assert_eq!(capped.overflow_note(), ", 92 k dropped (visible list full)");
    }

    #[test]
    fn the_list_grows_past_the_demand_and_never_shrinks() {
        let max = VISIBLE_MAX_CAPACITY;
        // Fits: unchanged, including a later frame that wants less.
        assert_eq!(grown_capacity(1 << 16, 15_000, max), 1 << 16);
        assert_eq!(grown_capacity(1 << 21, 10, max), 1 << 21);
        assert_eq!(grown_capacity(1 << 16, 1 << 16, max), 1 << 16);
        // Dropped: the power of two above 1.5 × the demand (1.14 M wanted → 2 M slots).
        assert_eq!(grown_capacity(1 << 16, 1_140_000, max), 1 << 21);
        assert_eq!(grown_capacity(1 << 16, (1 << 16) + 1, max), 1 << 17);
        // Capped by the id's slot bits, or by a lower fallback limit.
        assert_eq!(grown_capacity(1 << 16, 40_000_000, max), max);
        assert_eq!(grown_capacity(1 << 16, 1_000_000, 500_000), 500_000);
    }

    #[test]
    fn every_list_slot_fits_the_visibility_id() {
        // The id keeps 7 bits for the triangle (124 per cluster) and its top bit for the grass
        // blades (#300): the slot has the other 24.
        assert!(u64::from(VISIBLE_MAX_CAPACITY) <= 1 << (32 - 7 - 1));
    }

    #[test]
    fn the_software_raster_modes_parse_and_cycle() {
        for mode in SwRaster::ALL {
            assert_eq!(mode.name().parse::<SwRaster>(), Ok(mode));
            assert_eq!(mode.name().to_uppercase().parse::<SwRaster>(), Ok(mode));
        }
        assert!("sometimes".parse::<SwRaster>().is_err());
        assert_eq!(SwRaster::default(), SwRaster::Auto);
        let mut mode = SwRaster::Off;
        for _ in 0..SwRaster::ALL.len() {
            mode = mode.next();
        }
        assert_eq!(mode, SwRaster::Off, "R comes back to where it started");
    }

    #[test]
    fn instance_occlusion_turns_on_for_crowds_mostly_hidden() {
        // The city from its south edge: 493 k of the 500 k instances in the frustum hidden.
        assert!(instance_occlusion_worth_it(false, 493_000, 500_000));
        // `meshlets --side 700`: 46 % hidden, where the second cull cost more than it saved.
        assert!(!instance_occlusion_worth_it(false, 326_000, 713_000));
        // A small scene never repays the second cull.
        assert!(!instance_occlusion_worth_it(false, 1_100, 1_152));
        // Between the thresholds it keeps its state.
        assert!(instance_occlusion_worth_it(true, 55_000, 100_000));
        assert!(!instance_occlusion_worth_it(false, 55_000, 100_000));
        assert!(!instance_occlusion_worth_it(true, 40_000, 100_000));
        assert_eq!("ON".parse::<InstanceOcclusion>(), Ok(InstanceOcclusion::On));
    }

    #[test]
    fn auto_mode_switches_with_a_gap_between_its_thresholds() {
        const _: () = assert!(SW_RASTER_AUTO_OFF < SW_RASTER_AUTO_ON);
        let between = (SW_RASTER_AUTO_OFF + SW_RASTER_AUTO_ON) / 2;
        assert!(!software_worth_it(false, between), "stays off between");
        assert!(
            software_worth_it(false, SW_RASTER_AUTO_ON),
            "turns on at the upper one"
        );
        assert!(software_worth_it(true, between), "stays on between");
        assert!(
            !software_worth_it(true, SW_RASTER_AUTO_OFF - 1),
            "turns off below the lower one"
        );
    }

    #[test]
    fn the_software_samples_take_eight_bytes_a_pixel() {
        let extent = vk::Extent2D {
            width: 1600,
            height: 900,
        };
        assert_eq!(vis64_bytes(extent), 1600 * 900 * 8);
    }

    #[test]
    fn the_mesh_record_lists_up_to_four_roots() {
        let rock = forge_geom::procedural::asteroid(forge_core::Seed::new(7), 32, 1.0, 0.3);
        let mut mesh = MeshletMesh::build(&rock);
        let roots: Vec<u32> = (0..mesh.meshlets.len() as u32)
            .filter(|&i| mesh.meshlets[i as usize].parent_error.is_infinite())
            .collect();
        assert!((1..=MAX_SHORTCUT_ROOTS).contains(&roots.len()));
        let mut builder = MeshletSceneBuilder::new();
        builder.add_mesh(&mesh);
        let record = builder.meshes[0];
        assert_eq!(record.root_count as usize, roots.len());
        assert_eq!(record.roots[..roots.len()], roots[..]);
        let error = roots
            .iter()
            .map(|&r| mesh.meshlets[r as usize].self_error)
            .fold(0.0, f32::max);
        assert_eq!(record.root_error_max, error);
        assert!(record.root_reach_max > 0.0);
        let groups = record.meshlet_count.div_ceil(TASK_GROUP_SIZE);
        assert_eq!(record.work_bound(), groups.max(record.root_count));

        // More roots than the shortcut takes: the instances take work items.
        for m in mesh.meshlets.iter_mut().take(MAX_SHORTCUT_ROOTS + 1) {
            m.parent_error = f32::INFINITY;
        }
        builder.add_mesh(&mesh);
        assert_eq!(builder.meshes[1].root_count, 0);
    }

    /// Two systems reserve their own movers (#314): one after the other at the table's end, the
    /// scene's movers starting at the first's.
    #[test]
    fn movers_reserved_twice_follow_each_other() {
        let rock = forge_geom::procedural::asteroid(forge_core::Seed::new(7), 16, 1.0, 0.3);
        let mut builder = MeshletSceneBuilder::new();
        let mesh = builder.add_mesh(&MeshletMesh::build(&rock));
        builder.add_instance(mesh, Mat4::IDENTITY);
        let grass = builder.reserve_movers(&[(mesh, 3)]);
        let walkers = builder.reserve_movers(&[(mesh, 2)]);
        assert_eq!((grass, walkers), (1, 4));
        assert_eq!(builder.movers, Some(1));
        assert_eq!(builder.instances.len(), 6);
        // Each mover's id is its own index, as for a single reservation.
        assert!(
            builder.instances[1..]
                .iter()
                .zip(1u32..)
                .all(|(i, k)| i.id == k)
        );
    }

    /// A GPU test (`FORGE_GPU_TESTS=1`, D-105's second step): a remade texture's slot moves into
    /// each frame slot's table as the slot comes up, slot 0's too; the remap is done once every
    /// slot holds it; a scene built without streamed textures, or a slot no row uses, has none.
    #[test]
    fn a_remade_textures_slot_moves_into_every_frame_slots_table() {
        let Some(gpu) = forge_gpu::Headless::for_test(forge_gpu::headless::shaders_of(env!(
            "CARGO_MANIFEST_DIR"
        ))) else {
            return;
        };
        let rock = forge_geom::procedural::asteroid(forge_core::Seed::new(7), 16, 1.0, 0.3);
        let picture = |picture| {
            GpuMaterial::uv_test_row([0.0; 3]).showing(&crate::material::motion::Slide {
                picture,
                uv: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            })
        };
        let build = |streamed: bool| {
            let mut builder = MeshletSceneBuilder::new();
            let mesh = builder.add_mesh(&MeshletMesh::build(&rock));
            builder.add_instance(mesh, Mat4::IDENTITY);
            builder.set_material_rows(vec![picture(5), picture(6)]);
            builder.set_streamed_textures(streamed);
            builder.build(&gpu.device).unwrap()
        };
        let mut plain = build(false);
        assert_eq!(plain.remap_texture(5, 9), None);
        // A slideshow's picture stays: it is written into its row every frame.
        let mut builder = MeshletSceneBuilder::new();
        let mesh = builder.add_mesh(&MeshletMesh::build(&rock));
        builder.add_instance(mesh, Mat4::IDENTITY);
        builder.set_material_rows(vec![picture(5)]);
        builder.set_material_slides(
            0,
            crate::material::motion::Slideshow {
                pictures: vec![crate::material::motion::Slide {
                    picture: 5,
                    uv: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                }],
                seconds: 1.0,
                offset: 0.0,
            },
        );
        builder.set_streamed_textures(true);
        let mut shown = builder.build(&gpu.device).unwrap();
        assert_eq!(shown.remap_texture(5, 9), None);
        let mut scene = build(true);
        assert_eq!(scene.remap_texture(7, 9), None);
        let generation = scene.remap_texture(5, 9).unwrap();
        assert!(!scene.texture_remap_done(generation));
        let slot = |index, frame_number| FrameSlot {
            index,
            frame_number,
            previous_gpu_ms: None,
        };
        let read = |scene: &MeshletScene, index: usize, row: u64| {
            let buffer = match index {
                0 => &scene.materials,
                k => &scene.motions.as_ref().unwrap().extra[k - 1],
            };
            let mut out = [GpuMaterial::zeroed()];
            buffer.read(row * std::mem::size_of::<GpuMaterial>() as u64, &mut out);
            out[0].pictures()
        };
        for index in 0..FRAMES_IN_FLIGHT {
            assert_eq!(read(&scene, index, 0), (5, 5), "slot {index} before");
        }
        for (k, index) in (0..FRAMES_IN_FLIGHT).rev().enumerate() {
            assert!(!scene.texture_remap_done(generation));
            scene.material_table(slot(index, 10 + k as u64));
            assert_eq!(read(&scene, index, 0), (9, 9), "slot {index} after");
            assert_eq!(read(&scene, index, 1), (6, 6));
        }
        assert!(scene.texture_remap_done(generation));
        // A second remap waits for every slot again.
        let next = scene.remap_texture(6, 11).unwrap();
        assert!(next > generation && !scene.texture_remap_done(next));
    }

    /// A GPU test (`FORGE_GPU_TESTS=1`): a scene's moving row (D-104) goes into the frame slot's
    /// own table at the scene's clock, once a frame, and the slot's other rows stay as built.
    #[test]
    fn moving_material_rows_go_into_the_frame_slots_tables() {
        let Some(gpu) = forge_gpu::Headless::for_test(forge_gpu::headless::shaders_of(env!(
            "CARGO_MANIFEST_DIR"
        ))) else {
            return;
        };
        let rock = forge_geom::procedural::asteroid(forge_core::Seed::new(7), 16, 1.0, 0.3);
        let mut builder = MeshletSceneBuilder::new();
        let mesh = builder.add_mesh(&MeshletMesh::build(&rock));
        builder.add_instance(mesh, Mat4::IDENTITY);
        let still = GpuMaterial::uv_test_row([0.0; 3]);
        builder.set_material_rows(vec![still, GpuMaterial::uv_test_row([2.0; 3])]);
        builder.set_material_motion(
            1,
            MaterialMotion {
                scroll: [0.25, 0.0],
                glow: Some(crate::material::motion::Glow::Blink {
                    period: 1.0,
                    duty: 0.5,
                    phase: 0.0,
                    low: 0.5,
                    smooth: 0.0,
                }),
                flipbook: None,
            },
        );
        builder.set_material_slides(
            0,
            crate::material::motion::Slideshow {
                pictures: [5, 9]
                    .map(|picture| crate::material::motion::Slide {
                        picture,
                        uv: [[0.5, 0.0, 0.5], [0.0, 1.0, 0.0]],
                    })
                    .to_vec(),
                seconds: 1.0,
                offset: 0.0,
            },
        );
        let scene = builder.build(&gpu.device).unwrap();
        let motions = scene.motions.as_ref().unwrap();
        let pictures = |row: u64| {
            let mut out = [GpuMaterial::zeroed()];
            motions.extra[0].read(row * std::mem::size_of::<GpuMaterial>() as u64, &mut out);
            out[0].pictures()
        };
        let read = |row: u64| {
            let mut out = [GpuMaterial::zeroed()];
            motions.extra[0].read(row * std::mem::size_of::<GpuMaterial>() as u64, &mut out);
            out[0].motion_fields()
        };
        let slot = |frame_number| FrameSlot {
            index: 1,
            frame_number,
            previous_gpu_ms: None,
        };
        // Three quarters of a second in: scrolled by 0.1875, the blink off (half of 2).
        scene.set_material_clock(0.75);
        assert_eq!(scene.material_table(slot(9)), motions.extra[0].address());
        assert_eq!(read(1), ([1.0, 0.0, 0.1875], [0.0, 1.0, 0.0], [1.0; 3]));
        // Row 0 shows its slideshow's first picture, in the picture's transform.
        assert_eq!(pictures(0), (5, 5));
        assert_eq!(read(0).0, [0.5, 0.0, 0.5]);
        // The same frame keeps what it wrote; the next takes the clock.
        scene.set_material_clock(0.25);
        scene.material_table(slot(9));
        assert_eq!(read(1).0, [1.0, 0.0, 0.1875]);
        scene.material_table(slot(10));
        assert_eq!(read(1), ([1.0, 0.0, 0.0625], [0.0, 1.0, 0.0], [2.0; 3]));
        assert_eq!(pictures(0), (5, 5));
        scene.set_material_clock(1.5);
        scene.material_table(slot(12));
        assert_eq!(pictures(0), (9, 9));
        scene.set_material_clock(0.25);
        // Slot 0 reads the scene's own table, its moving row written there.
        let first = FrameSlot {
            index: 0,
            frame_number: 11,
            previous_gpu_ms: None,
        };
        assert_eq!(scene.material_table(first), scene.materials.address());
        let mut out = [GpuMaterial::zeroed()];
        scene
            .materials
            .read(std::mem::size_of::<GpuMaterial>() as u64, &mut out);
        assert_eq!(out[0].motion_fields().0, [1.0, 0.0, 0.0625]);
        // A row out of the table is refused (the rows that can't scroll: `material::motion`).
        let mut builder = MeshletSceneBuilder::new();
        let mesh = builder.add_mesh(&MeshletMesh::build(&rock));
        builder.add_instance(mesh, Mat4::IDENTITY);
        builder.set_material_rows(vec![still]);
        builder.set_material_motion(
            3,
            MaterialMotion {
                scroll: [1.0, 0.0],
                ..MaterialMotion::default()
            },
        );
        assert!(builder.build(&gpu.device).is_err());
    }

    /// The rays' worlds an instance is met by follow its visibility: every one by default, none
    /// for one only drawn (its rays skip the movers' structure when no mover is met by them).
    #[test]
    fn the_rays_worlds_follow_the_visibility() {
        assert_eq!(ray_worlds(Visibility::ALL.flags()), 15);
        let drawn = Visibility {
            drawn: true,
            ..Visibility::NONE
        };
        assert_eq!(ray_worlds(drawn.flags()), 0);
        assert_eq!(ray_worlds(Visibility::NONE.flags()), 0);
        let probes = Visibility {
            probes: true,
            ..Visibility::NONE
        };
        assert_eq!(ray_worlds(probes.flags()), 2);
    }

    /// D-114: a crown's volume is a mesh without clusters, sized by its spheres, and its instance
    /// is in none of the scene's worlds of rays (the crowns' structure is its own), nothing of
    /// it drawn.
    #[test]
    fn a_crown_volume_is_in_the_crowns_world_alone() {
        let sphere = |x: f32, radius: f32| raytrace::CrownSphere {
            centre: [x, 5.0, 0.0],
            radius,
            extinction: 0.2,
            core: 0.6 * radius,
        };
        let mut builder = MeshletSceneBuilder::new();
        let volume = builder.add_crown_volume(&[sphere(-2.0, 1.0), sphere(3.0, 2.0)]);
        let record = builder.meshes[volume.0 as usize];
        assert_eq!(record.meshlet_count, 0);
        // The spheres span x from -3 to 5 and y from 3 to 7: centred between, reaching both.
        assert_eq!(record.center, [1.0, 5.0, 0.0]);
        assert!((record.radius - 4.0).abs() < 1e-5, "{}", record.radius);
        builder.add_crown_instance(volume, Mat4::from_scale(Vec3::new(1.0, 2.0, 1.0)));
        let flags = builder.instances[0].flags;
        assert_eq!(ray_worlds(flags), 0);
        assert_ne!(flags & INSTANCE_CROWN, 0);
        assert_ne!(flags & INSTANCE_NO_RASTER, 0);
        // A plant's wood beside it: a mesh in the crowns' structure alone, as a mesh (its record
        // keeps its instance); its shadow proxy stays a far-shadow stand-in, marked.
        let rock = forge_geom::procedural::asteroid(forge_core::Seed::new(7), 16, 1.0, 0.3);
        let wood = builder.add_mesh(&MeshletMesh::build(&rock));
        builder.add_crown_world_instance(wood, Mat4::IDENTITY, MaterialTable::DEFAULT);
        let flags = builder.instances[1].flags;
        assert_eq!(ray_worlds(flags), 0);
        assert_eq!(flags & INSTANCE_CROWN, 0);
        assert_ne!(flags & INSTANCE_CROWN_WORLD, 0);
        builder.add_instance(wood, Mat4::IDENTITY);
        builder.set_instance_visibility(2, Visibility::FAR_SHADOWS);
        builder.set_crown_standin(2);
        let flags = builder.instances[2].flags;
        assert_eq!(ray_worlds(flags), 8);
        assert_ne!(flags & INSTANCE_CROWN_STANDIN, 0);
    }

    /// A GPU test (`FORGE_GPU_TESTS=1`, D-114): a scene with a crown's volume builds, under the
    /// validation layer, a structure of boxes for it beside its meshes', the scene's top-level
    /// structure and the crowns' own, and the rays' tables hold its spheres.
    #[test]
    fn a_crown_volume_builds_its_structure_of_boxes() {
        let Some(gpu) = forge_gpu::Headless::for_test(forge_gpu::headless::shaders_of(env!(
            "CARGO_MANIFEST_DIR"
        ))) else {
            return;
        };
        if !gpu.device.features().ray_query {
            return;
        }
        let rock = forge_geom::procedural::asteroid(forge_core::Seed::new(7), 16, 1.0, 0.3);
        let mut builder = MeshletSceneBuilder::new();
        builder.set_ray_traced(true);
        let mesh = builder.add_mesh(&MeshletMesh::build(&rock));
        builder.add_instance(mesh, Mat4::IDENTITY);
        let spheres: Vec<raytrace::CrownSphere> = (0..5)
            .map(|k| raytrace::CrownSphere {
                centre: [k as f32, 6.0, 0.0],
                radius: 1.5,
                extinction: 0.3,
                core: 0.9,
            })
            .collect();
        let volume = builder.add_crown_volume(&spheres);
        builder.add_crown_instance(volume, Mat4::from_translation(Vec3::new(0.0, 0.0, 4.0)));
        builder.add_crown_instance(volume, Mat4::from_scale(Vec3::new(1.0, 1.5, 0.8)));
        builder.add_crown_world_instance(mesh, Mat4::IDENTITY, MaterialTable::DEFAULT);
        builder.add_instance(mesh, Mat4::IDENTITY);
        builder.set_instance_visibility(4, Visibility::FAR_SHADOWS);
        builder.set_crown_standin(4);
        let mut scene = builder.build(&gpu.device).unwrap();
        let rays = scene.rays().expect("a ray-traced scene");
        assert_eq!(rays.crown_spheres, 5);
        scene.build_tlas(&gpu.device, &gpu.shaders).unwrap();
        assert_ne!(scene.rays().unwrap().tlas_address(), 0);
        assert_ne!(scene.rays().unwrap().crowns_tlas_address(), 0);
        // No validation error from the boxes' build or the records over them.
        gpu.finish().unwrap();
    }

    /// A mover given its own material rows keeps them in its record, which its templates copy;
    /// the others keep their mesh's.
    #[test]
    fn a_mover_keeps_the_material_it_is_given() {
        let rock = forge_geom::procedural::asteroid(forge_core::Seed::new(7), 16, 1.0, 0.3);
        let mut builder = MeshletSceneBuilder::new();
        let mesh = builder.add_mesh(&MeshletMesh::build(&rock));
        let first = builder.reserve_movers(&[(mesh, 3)]) as usize;
        let own = builder.instances[first].material;
        builder.set_instance_material(first + 1, MaterialId(own + 5));
        let materials: Vec<u32> = builder.instances[first..]
            .iter()
            .map(|i| i.material)
            .collect();
        assert_eq!(materials, [own, own + 5, own]);
    }

    /// D-075 step 3: a tree's cards leave the far shadow rays' world to its shadow proxy, which no
    /// other ray meets; every other instance is in both shadow worlds.
    #[test]
    fn far_shadows_are_a_world_of_their_own() {
        let cards = Visibility {
            probes: false,
            far_shadows: false,
            ..Visibility::ALL
        };
        assert_eq!(Visibility::ALL.flags(), 0);
        assert_eq!(
            cards.flags(),
            INSTANCE_NO_PROBE_RAYS | INSTANCE_NO_FAR_SHADOW_RAYS
        );
        assert_eq!(
            Visibility::FAR_SHADOWS.flags(),
            INSTANCE_NO_RASTER
                | INSTANCE_NO_SHADOW_RAYS
                | INSTANCE_NO_PROBE_RAYS
                | INSTANCE_NO_MIRROR_RAYS
        );
        // The probes' proxies stay out of both shadow worlds.
        assert_ne!(Visibility::PROBES.flags() & INSTANCE_NO_FAR_SHADOW_RAYS, 0);
        // What a room's cube leaves out is a bit of its own: a tree's cards, out of the probes'
        // rays, stay in the cubes.
        assert_eq!(cards.flags() & INSTANCE_NO_ROOM_LIGHT, 0);
        let furniture = Visibility {
            probes: false,
            rooms: false,
            ..Visibility::ALL
        };
        assert_eq!(
            furniture.flags(),
            INSTANCE_NO_PROBE_RAYS | INSTANCE_NO_ROOM_LIGHT
        );
        assert_eq!(
            ray_worlds(furniture.flags()),
            ray_worlds(INSTANCE_NO_PROBE_RAYS)
        );
        // A plant out of the heights still casts its shadow.
        let plant = Visibility {
            heights: false,
            ..Visibility::ALL
        };
        assert_eq!(plant.flags(), INSTANCE_NO_HEIGHTS);
        assert_eq!(ray_worlds(plant.flags()), 15);
        assert_ne!(Visibility::PROBES.flags() & INSTANCE_NO_SHADOW_RAYS, 0);
        let mut builder = MeshletSceneBuilder::new();
        builder.set_far_shadows(-5.0);
        assert_eq!(builder.far_shadows, 0.0);
        builder.set_far_shadows(60.0);
        assert_eq!(builder.far_shadows, 60.0);
    }

    /// D-110: `Visibility::fading` sets `INSTANCE_FADING` without affecting the default presets or
    /// ray-world masks.
    #[test]
    fn fading_visibility_sets_fading_bit() {
        assert_eq!(Visibility::ALL.flags() & INSTANCE_FADING, 0);
        assert_eq!(Visibility::NONE.flags() & INSTANCE_FADING, 0);
        let v = Visibility {
            fading: true,
            ..Visibility::ALL
        };
        assert_eq!(v.flags(), INSTANCE_FADING);
        assert_ne!(INSTANCE_VISIBILITY & INSTANCE_FADING, 0);
    }

    /// A ladder (D-075): the mesh names its next step, its instances' spheres hold the next
    /// mesh's, and they may list both meshes' work while they cross.
    #[test]
    fn a_ladder_grows_its_instances_sphere_and_work() {
        let small = forge_geom::procedural::asteroid(forge_core::Seed::new(7), 16, 1.0, 0.3);
        let large = forge_geom::procedural::asteroid(forge_core::Seed::new(8), 16, 1.6, 0.3);
        let mut builder = MeshletSceneBuilder::new();
        let near = builder.add_mesh(&MeshletMesh::build(&small));
        let far = builder.add_mesh(&MeshletMesh::build(&large));
        let alone = builder.meshes[near.0 as usize];
        assert_eq!(alone.ladder_next, u32::MAX);
        builder.set_ladder(near, far, 40.0, 0.25);
        assert!(builder.ladders);
        let record = builder.meshes[near.0 as usize];
        let next = builder.meshes[far.0 as usize];
        assert_eq!((record.ladder_next, record.ladder_px), (far.0, 40.0));
        let reach = (Vec3::from(next.center) - Vec3::from(record.center)).length() + next.radius;
        assert!(record.radius >= reach - 1e-5 && record.radius >= alone.radius);
        assert_eq!(
            record.center, alone.center,
            "the LOD tables are measured from it"
        );
        builder.add_instance(near, Mat4::from_scale(Vec3::splat(2.0)));
        assert_eq!(builder.instances[0].radius, record.radius * 2.0);
        assert_eq!(
            builder.work_bound,
            u64::from(record.work_bound() + next.work_bound())
        );
    }

    /// A ladder of three meshes (#332), its far end given first: the first mesh's sphere holds
    /// the whole ladder, and an instance's work is bound by the costliest two neighbours.
    #[test]
    fn a_ladder_of_three_holds_its_whole_chain() {
        let rock = |seed, radius, segments| {
            MeshletMesh::build(&forge_geom::procedural::asteroid(
                forge_core::Seed::new(seed),
                segments,
                radius,
                0.3,
            ))
        };
        let mut builder = MeshletSceneBuilder::new();
        let tree = builder.add_mesh(&rock(7, 1.0, 32));
        let stand_in = builder.add_mesh(&rock(8, 1.4, 16));
        let far = builder.add_mesh(&rock(9, 2.0, 8));
        builder.set_ladder(stand_in, far, 12.0, 0.25);
        builder.set_ladder(tree, stand_in, 40.0, 0.25);
        let [a, b, c] = [tree, stand_in, far].map(|m| builder.meshes[m.0 as usize]);
        assert_eq!((a.ladder_next, b.ladder_next), (stand_in.0, far.0));
        let reach = (Vec3::from(c.center) - Vec3::from(a.center)).length() + c.radius;
        assert!(a.radius >= reach - 1e-4, "{} against {reach}", a.radius);
        let pairs = (a.work_bound() + b.work_bound()).max(b.work_bound() + c.work_bound());
        assert_eq!(builder.ladder_work_bound(&a), pairs);
    }

    /// A fade (#343): a ladder to nothing, its sphere and work its own mesh's alone.
    #[test]
    fn a_fade_is_a_ladder_to_nothing() {
        let rock = forge_geom::procedural::asteroid(forge_core::Seed::new(7), 16, 1.0, 0.3);
        let mut builder = MeshletSceneBuilder::new();
        let mesh = builder.add_mesh(&MeshletMesh::build(&rock));
        let alone = builder.meshes[mesh.0 as usize];
        builder.set_fade(mesh, 24.0, 0.25);
        assert!(builder.ladders);
        let record = builder.meshes[mesh.0 as usize];
        assert_eq!(
            (record.ladder_next, record.ladder_px, record.ladder_band),
            (LADDER_VANISH, 24.0, 0.25)
        );
        assert_eq!((record.radius, record.center), (alone.radius, alone.center));
        builder.add_instance(mesh, Mat4::IDENTITY);
        assert_eq!(builder.work_bound, u64::from(record.work_bound()));
    }

    /// A step's own crossing is held to the crossing into it (#363): a shrub's shells, crossed
    /// into at 20 px, fade at 20 px rather than 40, whichever is given first; a tree's, crossed
    /// into at 55 px, keep their 40.
    #[test]
    fn a_steps_crossing_is_held_to_the_one_into_it() {
        let rock = |seed| {
            MeshletMesh::build(&forge_geom::procedural::asteroid(
                forge_core::Seed::new(seed),
                16,
                1.0,
                0.3,
            ))
        };
        let px = |builder: &MeshletSceneBuilder, m: MeshId| builder.meshes[m.0 as usize].ladder_px;
        let mut builder = MeshletSceneBuilder::new();
        let [cards, shells] = [7, 8].map(|seed| builder.add_mesh(&rock(seed)));
        builder.set_ladder(cards, shells, 20.0, 0.25);
        builder.set_fade(shells, 40.0, 0.25);
        assert_eq!(px(&builder, shells), 20.0);
        let [cards, shells] = [9, 10].map(|seed| builder.add_mesh(&rock(seed)));
        builder.set_fade(shells, 40.0, 0.25);
        builder.set_ladder(cards, shells, 20.0, 0.25);
        assert_eq!(px(&builder, shells), 20.0);
        let [cards, shells] = [11, 12].map(|seed| builder.add_mesh(&rock(seed)));
        builder.set_ladder(cards, shells, 55.0, 0.25);
        builder.set_fade(shells, 40.0, 0.25);
        assert_eq!(px(&builder, shells), 40.0);
    }
}
