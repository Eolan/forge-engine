//! Fog lit by the lamps (D-099, `shaders/fog.slang`): authored fog volumes (boxes with a
//! density, a height falloff, a colour and an absorption) laid into a froxel volume in front of
//! the camera, D-032's layout ([`crate::dust`]), each froxel lit by the frame's lamps whose reach
//! meets its column of the lamps' grid (#386, unshadowed), by the sun through a shadow ray and by
//! the probes' light (the sky's and the scene's bounce, glowing surfaces' included).
//!
//! Five graph passes a frame, over the HDR image before the upscaler:
//! - `fog/tiles` and `fog/bound` ([`FogParams::cull`]): each froxel column's farthest surface,
//!   from the depth, and the last slice lit, two past the farthest of the columns round it;
//! - `fog/light`: per froxel up to that slice (160 × 90 × 64, quadratic in depth to the volume's
//!   far end; those behind are marked, and a history reaching one is refused), the
//!   medium (the boxes there in priority order, each over the others by its edges' fade) and the
//!   light it scatters towards the camera (Henyey–Greenstein for the lamps and the sun; the
//!   probes' light every way alike, from their irradiance up and down), at a point jittered within
//!   the froxel each frame and blended into the froxel's history, last frame's volume read where
//!   the froxel's middle stood then ([`FogParams::history`]: the froxels' blocks and their crawl as
//!   the camera moves averaged away; without it, at the froxel's middle);
//! - `fog/integrate`: per froxel column, the light gathered and the transmittance to each slice;
//! - `fog/apply`: per pixel, the colour dimmed by the fog in front of it and brightened by what
//!   it scatters, by the pixel's depth (one trilinear read of the volume); beyond the froxels,
//!   first the distance fog ([`DistanceFog`], D-101), analytic: no volume of its own.
//!
//! The patent rules D-099 keeps (its search, 2026-11-04): one read of the volume a pixel, the
//! lamps' lists per world column filled by their reach, their weights analytic, one colour a
//! froxel.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use std::cell::Cell;

use forge_gpu::{
    Buffer, BufferAccess, BufferDesc, ComputePipelineDesc, Device, FRAMES_IN_FLIGHT, FrameGraph,
    FrameSlot, GraphImage, ImageAccess, ImageDesc, ImageHandle, MemoryCategory, MemoryLocation,
    Pipeline, Result, ShaderCompiler, ShaderStage, TransientDesc, vk,
};
use glam::{Mat4, Quat, Vec3};

const FROXELS_X: u32 = 160;
const FROXELS_Y: u32 = 90;
const SLICES: u32 = 64;
const GROUP: u32 = 8;
/// The most fog volumes a frame lays into its froxels: those nearest the camera that reach the
/// volume.
pub const MAX_FOG_BOXES: usize = 32;
/// The most lamps of the fog alone a frame weighs: those nearest the camera whose reach meets the
/// volume.
pub const MAX_FOG_LAMPS: usize = 256;
/// The share of a froxel's light its history keeps each frame ([`FogParams::history`]): about
/// ten frames' samples, jittered within the froxel, averaged (Hillaire 2015's, Unreal's 0.9).
const HISTORY_WEIGHT: f32 = 0.9;
/// The most the camera may move between two frames, metres, for the fog to keep its history:
/// beyond, a jump (a cut, a teleport, the scene's origin moved), and the froxels start afresh.
const HISTORY_JUMP: f32 = 4.0;
/// The cosine of the most it may turn between two frames (30°): the light scattered towards it
/// depends on its direction.
const HISTORY_TURN: f32 = 0.866;

/// Whether the camera of `view_proj` at `camera` continues last frame's (`previous` at
/// `previous_camera`): not further than [`HISTORY_JUMP`], not turned more than [`HISTORY_TURN`]
/// allows. The view direction is the projection's w row (`clip.w` is the depth along it).
fn continues(previous: Mat4, previous_camera: Vec3, view_proj: Mat4, camera: Vec3) -> bool {
    let forward = |m: Mat4| Vec3::new(m.x_axis.w, m.y_axis.w, m.z_axis.w).normalize_or_zero();
    previous_camera.distance(camera) <= HISTORY_JUMP
        && forward(previous).dot(forward(view_proj)) >= HISTORY_TURN
}

/// The frame's offset within each froxel, each axis −0.5 to 0.5: the R2 sequence (Roberts 2018,
/// the generalised golden ratio in three dimensions), a froxel's own offset added in the shader.
fn froxel_jitter(frame: u64) -> [f32; 3] {
    let g = 1.220_744_1_f64;
    let a = [1.0 / g, 1.0 / (g * g), 1.0 / (g * g * g)];
    let n = (frame % (1 << 20)) as f64;
    a.map(|a| ((0.5 + a * n).fract() - 0.5) as f32)
}

/// A fog volume: a box of fog in the scene frame.
#[derive(Clone, Copy, Debug)]
pub struct FogBox {
    /// The scene frame to the box's own: a unit cube centred on its origin.
    pub to_box: Mat4,
    /// Its centre and the radius of the sphere round it, metres (to keep only those near the
    /// volume).
    pub centre: Vec3,
    /// See `centre`.
    pub radius: f32,
    /// Its extinction at its floor, per metre.
    pub density: f32,
    /// How fast it thins with height above its floor, per metre (0: evenly).
    pub height_falloff: f32,
    /// The share of its extinction absorbed rather than scattered (0 to 1).
    pub absorption: f32,
    /// Where boxes overlap, the highest priority's medium.
    pub priority: f32,
    /// Its height, metres (the falloff's and the blend's scale).
    pub height: f32,
    /// How far in from its faces it fades in, metres.
    pub blend: f32,
    /// The colour its scattering takes (linear).
    pub tint: Vec3,
    /// The share of the probes' light its fog scatters (an authored volume's ambient scale: 0
    /// keeps a room's haze to its lamps; 1 by default).
    pub ambient: f32,
}

impl FogBox {
    /// A box of `size` metres (x, y up, z) at `centre`, turned by `rotation`, of `density` per
    /// metre at its floor, thinning by `height_falloff` per metre above it, absorbing that share
    /// of its extinction, its priority among overlapping boxes, fading in over `blend` metres
    /// from its faces, its scattering's colour `tint`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        centre: Vec3,
        rotation: Quat,
        size: Vec3,
        density: f32,
        height_falloff: f32,
        absorption: f32,
        priority: f32,
        blend: f32,
        tint: Vec3,
    ) -> Self {
        let size = size.abs().max(Vec3::splat(0.01));
        Self {
            to_box: Mat4::from_scale_rotation_translation(size, rotation, centre).inverse(),
            centre,
            radius: size.length() * 0.5,
            density,
            height_falloff,
            absorption,
            priority,
            height: size.y,
            blend,
            tint,
            ambient: 1.0,
        }
    }

    /// The same box in a frame whose origin stands at `-offset` in this one: moved by `offset`.
    pub fn moved(&self, offset: Vec3) -> Self {
        Self {
            to_box: self.to_box * Mat4::from_translation(-offset),
            centre: self.centre + offset,
            ..*self
        }
    }
}

/// Mirrors `FogBox` in `fog.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuFogBox {
    rows: [[f32; 4]; 3],
    medium: [f32; 4],
    shape: [f32; 4],
    tint: [f32; 4],
}

/// The most lamps a froxel tests by a shadow ray ([`FogParams::lamp_shadows`];
/// `FOG_SHADOW_RAYS` in `fog.slang`).
pub const FOG_SHADOW_RAYS: u32 = 4;

/// Mirrors `Fog` in `fog.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuFog {
    inv_view_proj: [f32; 16],
    camera: [f32; 4],
    sun: [f32; 4],
    sun_color: [f32; 4],
    global: [f32; 4],
    scales: [f32; 4],
    phase: [f32; 4],
    frame: u64,
    boxes: u64,
    fog_lamps: u64,
    probes: u64,
    sky: u64,
    box_count: u32,
    light: u32,
    light_sampled: u32,
    volume: u32,
    volume_sampled: u32,
    depth: u32,
    color: u32,
    width: u32,
    height: u32,
    fog_lamp_count: u32,
    /// Last frame's view-projection (camera-relative, its jitter included).
    prev_view_proj: [f32; 16],
    /// xyz: last frame's camera in the scene frame; w: the history's weight (0: none read).
    prev_camera: [f32; 4],
    /// xyz: this frame's offset within the froxels (`froxel_jitter`, 0 without a history); w: 0.
    jitter: [f32; 4],
    /// The exposure last frame's history was lit at (0: none), and this frame's: both the CPU's.
    last_exposure: f32,
    exposure: f32,
    /// Sampled index of last frame's history, storage index of this frame's.
    history_read: u32,
    history_write: u32,
    /// This frame's turn (0 or 1): its history's slot.
    parity: u32,
    /// The froxel columns' farthest surfaces (storage, then sampled), and 1 to cull behind them.
    tiles: u32,
    tiles_sampled: u32,
    cull: u32,
    /// Each column's last slice lit (storage, then sampled).
    bound: u32,
    bound_sampled: u32,
    /// 1: the froxels hold fog (a box's, the fog everywhere's) and `fog/apply` lays them; 0: the
    /// distance fog alone, the froxels' passes not run.
    froxels: u32,
    pad: u32,
    /// The distance fog ([`DistanceFog`]): its range and height, layers, near colour and the
    /// sun's scale, far colour and the sky's, phase and on (`distance_*` in `fog.slang`).
    distance: [[f32; 4]; 5],
    /// The sun's shadow rings' record (D-108), read where there is no structure; 0: none.
    rings: u64,
    rings_pad: [u32; 2],
}

/// What a frame's fog needs.
#[derive(Clone, Copy)]
pub struct FogParams {
    /// The drawing camera's view-projection, camera-relative, jitter included.
    pub view_proj: Mat4,
    /// The camera in the scene frame.
    pub camera: Vec3,
    /// The volume's far end, metres.
    pub far: f32,
    /// Towards the sun.
    pub sun_dir: Vec3,
    /// The sunlight's colour.
    pub sun_color: Vec3,
    /// The sun's illuminance times the frame's exposure.
    pub sun_illuminance: f32,
    /// The phase's anisotropy g for the sun's light (0: every way alike).
    pub anisotropy: f32,
    /// The phase's anisotropy g for the lamps' light. An authored environment gives its sun's
    /// (`globalLightAnisotropy`, 0.8 in a shipped city's), not its lamps': at 0.8 for them too,
    /// every strong lamp seen through the fog lit a ball of haze round it, 45 times its light
    /// scattered every way alike. Both are held within ±0.95 (at 1 the phase is no longer one).
    pub lamp_anisotropy: f32,
    /// The lamps' shadows in the fog (D-099's option): at each froxel, its strongest lamps (up to
    /// this many, at most [`FOG_SHADOW_RAYS`]) that give a tenth or more of its lamps' light, a
    /// shadow ray to each; the rest unshadowed, as are the lamps of the fog alone and those
    /// casting no shadow. 0: every lamp unshadowed, the source's raster mode's look.
    pub lamp_shadows: u32,
    /// The resolve's frame record ([`crate::MeshletRenderer::frame_address`]): its lamps, their
    /// grid, the TLAS.
    pub frame: u64,
    /// The movers' structures, for the shadow rays.
    pub movers: Option<crate::MoversFrame>,
    /// The scene's own fog everywhere, under its boxes (none: the boxes' alone).
    pub global: Option<GlobalFog>,
    /// How strongly the sun's light, then the lamps', scatter in the fog (1: whole). An authored
    /// city's environment lets a hundredth of its sun into its fog.
    pub light_scales: [f32; 2],
    /// How strongly the probes' light scatters in the fog everywhere, then in the boxes (each
    /// times its own [`FogBox::ambient`]): 1 whole, 0 none. An authored city's environment lets a
    /// twentieth of it into its fog everywhere by day, all of it twice over by night.
    pub ambient: [f32; 2],
    /// This frame's probes ([`crate::Probes::update`]), whose light the fog scatters; none: the
    /// open sky's (`sky`), as a surface takes it without them.
    pub probes: Option<crate::probes::ProbeLight>,
    /// The sky's light this frame: the probes' lookup falls back to it where they leave a point.
    pub sky: Option<crate::SkyLight>,
    /// Each froxel lit at a point jittered within it each frame and blended into its history
    /// (last frame's volume where the froxel's middle stood then, [`HISTORY_WEIGHT`] of it): the
    /// froxels' 16-pixel blocks and their crawl in motion averaged away. Off: at the froxel's
    /// middle, alone, as before (the A/B).
    pub history: bool,
    /// The frame's pre-exposure (the renderer's): last frame's history, lit at its own, is brought
    /// to it.
    pub exposure: f32,
    /// Froxels behind every surface their column and its neighbours show (two slices past them)
    /// are not lit: no pixel reads them. They are marked, so that a froxel whose history reaches
    /// one (uncovered as the camera moves) is lit afresh rather than taking stale light. Off: every
    /// froxel lit, as before (the A/B).
    pub cull: bool,
    /// The scene's distance fog beyond the froxels (D-101), none: the froxels' alone.
    pub distance: Option<DistanceFog>,
    /// The sun's shadow rings (D-108 step 5): the sun's shadow where there is no structure to
    /// trace (a device without ray queries). None: the sun is seen there.
    pub sun_rings: Option<crate::SunRings>,
    /// The lamps' shadow atlas's composed layer (D-108), which the frame record's atlas reads:
    /// the strong lamps' shadows where there is no structure to trace. None: unshadowed there.
    pub lamp_atlas: Option<ImageHandle>,
    /// The reflection cubes' atlas this frame (D-108 step 4), when the frame record's ambient
    /// reads them: the light round a froxel where there are no probes. None: the open sky's.
    pub cube_atlas: Option<ImageHandle>,
}

/// A scene's distance fog (D-101): an exponential height fog beyond the froxels, two layers
/// integrated in closed form along each pixel's ray from [`Self::start`] to its surface (the sky's
/// as far as the layers reach), lit by the sun through a phase and by the sky's light, unshadowed:
/// the haze over an authored city's far streets and skyline, the near fog left to the froxels.
/// The exponential height fog of games (Unreal Engine's: a start distance, a second layer as its
/// fourth version's; the closed form after Quilez's "Fog" article), lit here by the sun through a
/// Henyey–Greenstein phase; applied by `fog/apply` under the froxels' fog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistanceFog {
    /// Where it starts, metres from the camera: nothing nearer, and never nearer than the
    /// froxel volume's far end ([`FogParams::far`]: the froxels' fog is there).
    pub start: f32,
    /// Where its colour has become [`Self::far_color`], metres from the camera.
    pub far: f32,
    /// The height in the scene frame its layers' densities are given at, metres.
    pub height: f32,
    /// Its two layers: each its extinction per metre at [`Self::height`] and how fast it thins
    /// above it, per metre (thicker below). A layer of density 0 is none.
    pub layers: [[f32; 2]; 2],
    /// The colour its scattering takes at its start (an albedo per channel)...
    pub near_color: Vec3,
    /// ...and from [`Self::far`] on, linear between.
    pub far_color: Vec3,
    /// How strongly the sun's light, then the sky's, scatter in it (1: whole).
    pub light_scales: [f32; 2],
    /// The phase's anisotropy g for the sun's light (held within ±0.95).
    pub anisotropy: f32,
    /// The elevation, radians, its cover of the sky fades out at, from the horizon (an authored
    /// sky's band of haze); 0: as far as its layers reach.
    pub sky_end: f32,
}

impl DistanceFog {
    /// Whether it fogs anything: a layer with a density.
    pub fn active(&self) -> bool {
        self.layers.iter().any(|l| l[0] > 0.0)
    }

    /// Its optical depth along `direction` (normalized) from a camera at `camera_height` in the
    /// scene frame, `from` to `to` metres: each layer's extinction integrated in closed form, each
    /// end's exponent (the layer's thinning to that point's height) held within −80 and 20 (deep
    /// under a layer's height it thickens no further), and a ray that crosses less than a
    /// thousandth of an e-fold taken as level (`distance_fog_depth` in `fog.slang`).
    pub fn optical_depth(&self, camera_height: f32, direction: Vec3, from: f32, to: f32) -> f32 {
        let y0 = camera_height - self.height;
        let length = (to - from).max(0.0);
        self.layers
            .iter()
            .filter(|l| l[0] > 0.0)
            .map(|&[density, falloff]| {
                let falloff = falloff.max(0.0);
                let a = falloff * direction.y;
                let near = (-falloff * y0 - a * from).clamp(-80.0, 20.0);
                if (a * length).abs() < 1e-3 {
                    density * near.exp() * length
                } else {
                    let far = (-falloff * y0 - a * to).clamp(-80.0, 20.0);
                    density * ((near.exp() - far.exp()) / a).max(0.0)
                }
            })
            .sum()
    }
}

/// A scene's fog everywhere (D-099): an authored environment's volumetric fog, the boxes laid
/// over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobalFog {
    /// Its extinction, per metre.
    pub density: f32,
    /// The height in the scene frame up to which it is even, metres.
    pub height: f32,
    /// How fast it thins above that height, per metre.
    pub falloff: f32,
    /// The share of its extinction absorbed (0 to 1).
    pub absorption: f32,
}

/// The passes' pipelines and the per-frame parameters and boxes.
pub struct FogVolume {
    light: Pipeline,
    integrate: Pipeline,
    tiles: Pipeline,
    bound: Pipeline,
    apply: Pipeline,
    params: Vec<Buffer>,
    boxes: Vec<Buffer>,
    lamps: Vec<Buffer>,
    /// The froxels' light of the last frame and of this one, in turns (`frame` % 2 written).
    history: [GraphImage; 2],
    /// Frames drawn, and the last one's view-projection, camera and exposure (none: no history
    /// to read).
    frame: Cell<u64>,
    last: Cell<Option<(Mat4, Vec3, f32)>>,
}

impl FogVolume {
    /// Compiles the passes; `fog_light_main` traces, so the device needs ray queries.
    pub fn new(device: &Arc<Device>, shaders: &ShaderCompiler) -> Result<Self> {
        let compute = |entry: &str, name: &str| -> Result<Pipeline> {
            let module = device.create_shader_module(
                &shaders.compile("fog.slang", entry, ShaderStage::Compute)?,
                name,
            )?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: 8,
                name,
            });
            device.destroy_shader_module(module);
            pipeline
        };
        let buffers = |size: usize, name: &str| {
            (0..FRAMES_IN_FLIGHT)
                .map(|i| {
                    device.create_buffer(BufferDesc {
                        size: size as u64,
                        usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                        location: MemoryLocation::CpuToGpu,
                        category: MemoryCategory::Frame,
                        name: &format!("{name} {i}"),
                    })
                })
                .collect::<Result<Vec<_>>>()
        };
        Ok(Self {
            // Without ray queries, the entry that holds none (D-108 step 5).
            light: compute(
                if device.features().ray_query {
                    "fog_light_main"
                } else {
                    "fog_light_rings_main"
                },
                "fog light",
            )?,
            integrate: compute("fog_integrate_main", "fog integrate")?,
            tiles: compute("fog_tiles_main", "fog tiles")?,
            bound: compute("fog_bound_main", "fog bound")?,
            apply: compute("fog_apply_main", "fog apply")?,
            params: buffers(std::mem::size_of::<GpuFog>(), "fog")?,
            boxes: buffers(
                std::mem::size_of::<GpuFogBox>() * MAX_FOG_BOXES,
                "fog boxes",
            )?,
            lamps: buffers(
                std::mem::size_of::<crate::lamps::GpuLamp>() * MAX_FOG_LAMPS,
                "fog lamps",
            )?,
            history: [0, 1]
                .map(|i| {
                    GraphImage::new(
                        device,
                        ImageDesc {
                            width: FROXELS_X * SLICES,
                            height: FROXELS_Y,
                            format: vk::Format::R16G16B16A16_SFLOAT,
                            usage: vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
                            aspect: vk::ImageAspectFlags::COLOR,
                            mip_levels: 1,
                            name: if i == 0 {
                                "fog history a"
                            } else {
                                "fog history b"
                            },
                        },
                    )
                })
                .into_iter()
                .collect::<Result<Vec<_>>>()?
                .try_into()
                .unwrap_or_else(|_| unreachable!("two histories")),
            frame: Cell::new(0),
            last: Cell::new(None),
        })
    }

    /// Forgets the history: the next frame starts the froxels' light afresh (a cut: its light
    /// depends on the view's direction).
    pub fn reset_history(&self) {
        self.last.set(None);
    }

    /// Declares the passes over `color` (the HDR image, read and written) behind and over
    /// what `depth` shows, the fog of `boxes` that reach the volume (the nearest
    /// [`MAX_FOG_BOXES`]), lit by the frame's lamps (each by its [`crate::lamps::Lamp::fog`]
    /// share) and by `fog_lamps`, lamps of the fog alone in the scene frame (the nearest
    /// [`MAX_FOG_LAMPS`] whose reach meets the volume), over the scene's fog everywhere
    /// ([`FogParams::global`]). A box of no fog cuts a hole in that fog. Nothing when there is no
    /// fog to draw. The volume ends [`FogParams::far`] from the camera: past it, the fog
    /// everywhere adds no more.
    #[allow(clippy::too_many_arguments)]
    pub fn draw<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        params: FogParams,
        boxes: &[FogBox],
        fog_lamps: &[crate::lamps::Lamp],
        depth: ImageHandle,
        color: ImageHandle,
        extent: vk::Extent2D,
    ) {
        // The boxes nearest the camera by their bounding spheres (a large box round the camera
        // first, whatever its centre's distance), then laid in priority order, ties by their order
        // in the scene: the shader blends each covering box over those before it.
        let gap = |b: &FogBox| b.centre.distance(params.camera) - b.radius;
        let mut near: Vec<(usize, &FogBox)> = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.density >= 0.0 && gap(b) < params.far)
            .collect();
        let global_fog = params.global.is_some_and(|g| g.density > 0.0);
        // The distance fog alone runs the froxels' passes too (empty): `fog/apply` lays both.
        let distance = params.distance.filter(DistanceFog::active);
        if (near.is_empty() || !near.iter().any(|(_, b)| b.density > 0.0))
            && !global_fog
            && distance.is_none()
        {
            // No fog this frame: the history, when it comes back, starts afresh.
            self.last.set(None);
            return;
        }
        // The distance fog alone (a scene's haze with no box and no fog everywhere): the froxels
        // would hold none, and lighting them cost the village's frame 0.31 ms (D-113). Only
        // `fog/apply` runs, laying the distance fog; the history starts afresh when froxels come.
        if !global_fog && !near.iter().any(|(_, b)| b.density > 0.0) {
            self.last.set(None);
            if let Some(d) = distance {
                self.draw_distance_alone(graph, slot, &params, d, depth, color, extent);
            }
            return;
        }
        near.sort_by(|a, b| gap(a.1).total_cmp(&gap(b.1)));
        near.truncate(MAX_FOG_BOXES);
        near.sort_by(|a, b| a.1.priority.total_cmp(&b.1.priority).then(a.0.cmp(&b.0)));
        let gpu_boxes: Vec<GpuFogBox> = near
            .iter()
            .map(|&(_, b)| {
                let m = b.to_box.transpose();
                GpuFogBox {
                    rows: [
                        m.x_axis.to_array(),
                        m.y_axis.to_array(),
                        m.z_axis.to_array(),
                    ],
                    medium: [
                        b.density.max(0.0),
                        b.height_falloff.max(0.0),
                        b.absorption.clamp(0.0, 1.0),
                        b.priority,
                    ],
                    shape: [b.height, b.blend, b.ambient.max(0.0), 0.0],
                    tint: b.tint.extend(0.0).to_array(),
                }
            })
            .collect();
        self.boxes[slot.index].write(0, &gpu_boxes);
        // The fog's own lamps whose reach meets the volume, the nearest first.
        let mut lit: Vec<(f32, crate::lamps::GpuLamp)> = fog_lamps
            .iter()
            .filter(|l| l.candela > 0.0 && l.fog > 0.0 && l.reach() > 0.0)
            .map(|l| {
                let g = crate::lamps::gpu_lamp(l, 1.0);
                (l.position.distance(params.camera) - g.colour_reach[3], g)
            })
            .filter(|(gap, _)| *gap < params.far)
            .collect();
        lit.sort_by(|a, b| a.0.total_cmp(&b.0));
        lit.truncate(MAX_FOG_LAMPS);
        let gpu_lamps: Vec<crate::lamps::GpuLamp> = lit.into_iter().map(|(_, g)| g).collect();
        if !gpu_lamps.is_empty() {
            self.lamps[slot.index].write(0, &gpu_lamps);
        }
        let fog_lamp_count = gpu_lamps.len() as u32;
        let lamps_address = self.lamps[slot.index].address();
        let box_count = gpu_boxes.len() as u32;
        let boxes_address = self.boxes[slot.index].address();
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let atlas = |name: &'static str| TransientDesc {
            name,
            width: FROXELS_X * SLICES,
            height: FROXELS_Y,
            format: vk::Format::R16G16B16A16_SFLOAT,
            usage: vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
        };
        let volume = graph.transient(atlas("fog volume"));
        // The history: this frame's to write, last frame's to read (when there is one).
        let frame_index = self.frame.get();
        let parity = (frame_index % 2) as usize;
        let this = graph.import(&self.history[parity]);
        let last = self
            .last
            .get()
            .filter(|&(vp, cam, _)| {
                params.history && continues(vp, cam, params.view_proj, params.camera)
            })
            .map(|prev| (graph.import(&self.history[1 - parity]), prev));
        let jitter = if params.history {
            froxel_jitter(frame_index)
        } else {
            [0.0; 3]
        };
        self.frame.set(frame_index + 1);
        self.last
            .set(Some((params.view_proj, params.camera, params.exposure)));
        let buffer: &'f Buffer = &self.params[slot.index];
        let address = buffer.address();
        let inverse = params.view_proj.inverse();
        let pipeline = &self.light;
        // The probes' light needs both the probes and the sky's (their lookup's fallback).
        // The sky's light (without probes, the open sky's alone, as surfaces take it).
        // The distance fog's sky light needs the sky alone, never the probes.
        let froxel_sky = params
            .sky
            .filter(|_| params.ambient.iter().any(|&a| a > 0.0));
        let sky = froxel_sky.or(params
            .sky
            .filter(|_| distance.is_some_and(|d| d.light_scales[1] > 0.0)));
        let probes = params.probes.filter(|_| froxel_sky.is_some());
        // The froxel columns' farthest surfaces and last slices lit, for the cull (`FogParams::cull`).
        let bound = params.cull.then(|| {
            let tiles = graph.transient(TransientDesc {
                name: "fog tiles",
                width: FROXELS_X,
                height: FROXELS_Y,
                format: vk::Format::R32_SFLOAT,
                usage: vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
                aspect: vk::ImageAspectFlags::COLOR,
                mip_levels: 1,
            });
            let pipeline = &self.tiles;
            graph
                .pass("fog/tiles")
                .image(depth, ImageAccess::Sampled(compute))
                .image(tiles, ImageAccess::StorageWrite(compute))
                .run(move |resources, commands| {
                    buffer.write(
                        std::mem::offset_of!(GpuFog, depth) as u64,
                        &[resources.sampled(depth).0],
                    );
                    buffer.write(
                        std::mem::offset_of!(GpuFog, tiles) as u64,
                        &[resources.storage(tiles, 0).0, resources.sampled(tiles).0],
                    );
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(pipeline, &address);
                    commands.dispatch(FROXELS_X.div_ceil(GROUP), FROXELS_Y.div_ceil(GROUP), 1);
                    Ok(())
                });
            let bound = graph.transient(TransientDesc {
                name: "fog bound",
                width: FROXELS_X,
                height: FROXELS_Y,
                format: vk::Format::R32_SFLOAT,
                usage: vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
                aspect: vk::ImageAspectFlags::COLOR,
                mip_levels: 1,
            });
            let pipeline = &self.bound;
            graph
                .pass("fog/bound")
                .image(tiles, ImageAccess::Sampled(compute))
                .image(bound, ImageAccess::StorageWrite(compute))
                .run(move |resources, commands| {
                    buffer.write(
                        std::mem::offset_of!(GpuFog, bound) as u64,
                        &[resources.storage(bound, 0).0, resources.sampled(bound).0],
                    );
                    commands.bind_pipeline(pipeline);
                    commands.push_constants(pipeline, &address);
                    commands.dispatch(FROXELS_X.div_ceil(GROUP), FROXELS_Y.div_ceil(GROUP), 1);
                    Ok(())
                });
            bound
        });
        // On the graphics queue: on the async one it shared the GPU with the lamps' ReSTIR, and the
        // private district's path took longer (2026-11-05). It writes the history alone (the
        // integration reads it) and takes the exposures from the CPU: no transient of its own, no
        // buffer it reads and writes.
        let mut pass = graph
            .pass("fog/light")
            .image(this, ImageAccess::StorageWrite(compute))
            .with(|p| crate::MoversFrame::declare(params.movers, p, compute, true))
            .with(|p| crate::SunRings::declare(params.sun_rings, p, compute));
        for image in [params.lamp_atlas, params.cube_atlas].into_iter().flatten() {
            pass = pass.image(image, ImageAccess::Sampled(compute));
        }
        if let Some((last, _)) = last {
            pass = pass.image(last, ImageAccess::Sampled(compute));
        }
        if let Some(bound) = bound {
            pass = pass.image(bound, ImageAccess::Sampled(compute));
        }
        let (prev_view_proj, prev_camera, last_exposure) =
            last.map_or(([0.0; 16], [0.0; 4], 0.0), |(_, (vp, cam, exposure))| {
                (
                    vp.to_cols_array(),
                    cam.extend(HISTORY_WEIGHT).to_array(),
                    exposure,
                )
            });
        // The history's indices are its own; the transients' (the volume, the depth, the colour)
        // are written by `fog/integrate`, whose pass declares the volume.
        let history_write = self.history[parity].storage(0).0;
        let history_sampled = self.history[parity].sampled().0;
        let history_read = last.map_or(u32::MAX, |_| self.history[1 - parity].sampled().0);
        if let Some(sky) = sky {
            pass = pass.buffer(sky.buffer, BufferAccess::ShaderRead(compute));
        }
        if let Some(p) = probes {
            pass = pass
                .buffer(p.data, BufferAccess::ShaderRead(compute))
                .buffer(p.region, BufferAccess::ShaderRead(compute))
                .with(|b| p.declare_tables(b, compute))
                .image(p.irradiance, ImageAccess::Sampled(compute))
                .image(p.distance, ImageAccess::Sampled(compute));
        }
        let probes_address = probes.map_or(0, |p| p.address);
        let sky_address = sky.map_or(0, |s| s.address);
        buffer.write(
            0,
            &[GpuFog {
                inv_view_proj: inverse.to_cols_array(),
                camera: params.camera.extend(params.far).to_array(),
                sun: params
                    .sun_dir
                    .normalize_or(Vec3::Y)
                    .extend(params.sun_illuminance)
                    .to_array(),
                sun_color: params
                    .sun_color
                    .extend(params.anisotropy.clamp(-0.95, 0.95))
                    .to_array(),
                global: params.global.map_or([0.0; 4], |g| {
                    [
                        g.density.max(0.0),
                        g.height,
                        g.falloff.max(0.0),
                        g.absorption.clamp(0.0, 1.0),
                    ]
                }),
                scales: [
                    params.light_scales[0],
                    params.light_scales[1],
                    params.ambient[1].max(0.0),
                    params.ambient[0].max(0.0),
                ],
                phase: [
                    params.lamp_anisotropy.clamp(-0.95, 0.95),
                    params.lamp_shadows.min(FOG_SHADOW_RAYS) as f32,
                    0.0,
                    0.0,
                ],
                frame: params.frame,
                boxes: boxes_address,
                fog_lamps: lamps_address,
                probes: probes_address,
                sky: sky_address,
                box_count,
                light: history_write,
                light_sampled: history_sampled,
                volume: 0,
                volume_sampled: 0,
                depth: 0,
                color: 0,
                width: extent.width,
                height: extent.height,
                fog_lamp_count,
                prev_view_proj,
                prev_camera,
                jitter: [jitter[0], jitter[1], jitter[2], 0.0],
                last_exposure,
                exposure: params.exposure,
                history_read,
                history_write,
                parity: parity as u32,
                tiles: 0,
                tiles_sampled: 0,
                cull: u32::from(params.cull),
                bound: 0,
                bound_sampled: 0,
                froxels: 1,
                pad: 0,
                distance: distance.map_or([[0.0; 4]; 5], |d| distance_record(&d, &params)),
                rings: crate::SunRings::address(params.sun_rings),
                rings_pad: [0; 2],
            }],
        );
        pass.run(move |_, commands| {
            commands.bind_pipeline(pipeline);
            commands.push_constants(pipeline, &address);
            commands.dispatch(FROXELS_X.div_ceil(GROUP), FROXELS_Y.div_ceil(GROUP), SLICES);
            Ok(())
        });
        let pipeline = &self.integrate;
        // It reads the froxels' light from this frame's history, which `fog/light` wrote.
        graph
            .pass("fog/integrate")
            .image(this, ImageAccess::StorageRead(compute))
            .image(volume, ImageAccess::StorageWrite(compute))
            .run(move |resources, commands| {
                buffer.write(
                    std::mem::offset_of!(GpuFog, volume) as u64,
                    &[
                        resources.storage(volume, 0).0,
                        resources.sampled(volume).0,
                        resources.sampled(depth).0,
                        resources.storage(color, 0).0,
                    ],
                );
                commands.bind_pipeline(pipeline);
                commands.push_constants(pipeline, &address);
                commands.dispatch(FROXELS_X.div_ceil(GROUP), FROXELS_Y.div_ceil(GROUP), 1);
                Ok(())
            });
        let pipeline = &self.apply;
        let mut pass = graph
            .pass("fog/apply")
            .image(volume, ImageAccess::Sampled(compute))
            .image(depth, ImageAccess::Sampled(compute))
            .image(color, ImageAccess::StorageReadWrite(compute));
        // The distance fog's sky light.
        if let Some(sky) = sky.filter(|_| distance.is_some()) {
            pass = pass.buffer(sky.buffer, BufferAccess::ShaderRead(compute));
        }
        pass.run(move |_, commands| {
            commands.bind_pipeline(pipeline);
            commands.push_constants(pipeline, &address);
            commands.dispatch(
                extent.width.div_ceil(GROUP),
                extent.height.div_ceil(GROUP),
                1,
            );
            Ok(())
        });
    }

    /// The distance fog `d` alone over `color` (the froxels empty): `fog/apply` without the
    /// volume, its record the camera's, the sun's, the sky's and the fog's own.
    #[allow(clippy::too_many_arguments)]
    fn draw_distance_alone<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        params: &FogParams,
        d: DistanceFog,
        depth: ImageHandle,
        color: ImageHandle,
        extent: vk::Extent2D,
    ) {
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let buffer: &'f Buffer = &self.params[slot.index];
        let address = buffer.address();
        let sky = params.sky.filter(|_| d.light_scales[1] > 0.0);
        buffer.write(
            0,
            &[GpuFog {
                inv_view_proj: params.view_proj.inverse().to_cols_array(),
                camera: params.camera.extend(params.far).to_array(),
                sun: params
                    .sun_dir
                    .normalize_or(Vec3::Y)
                    .extend(params.sun_illuminance)
                    .to_array(),
                sun_color: params
                    .sun_color
                    .extend(params.anisotropy.clamp(-0.95, 0.95))
                    .to_array(),
                sky: sky.map_or(0, |s| s.address),
                width: extent.width,
                height: extent.height,
                exposure: params.exposure,
                froxels: 0,
                history_read: u32::MAX,
                distance: distance_record(&d, params),
                rings: crate::SunRings::address(params.sun_rings),
                ..Zeroable::zeroed()
            }],
        );
        let pipeline = &self.apply;
        let mut pass = graph
            .pass("fog/apply")
            .image(depth, ImageAccess::Sampled(compute))
            .image(color, ImageAccess::StorageReadWrite(compute));
        if let Some(sky) = sky {
            pass = pass.buffer(sky.buffer, BufferAccess::ShaderRead(compute));
        }
        pass.run(move |resources, commands| {
            buffer.write(
                std::mem::offset_of!(GpuFog, depth) as u64,
                &[resources.sampled(depth).0, resources.storage(color, 0).0],
            );
            commands.bind_pipeline(pipeline);
            commands.push_constants(pipeline, &address);
            commands.dispatch(
                extent.width.div_ceil(GROUP),
                extent.height.div_ceil(GROUP),
                1,
            );
            Ok(())
        });
    }
}

/// The distance fog's part of the fog's record (`distance_*` in `fog.slang`): its range and height,
/// layers, near colour and the sun's scale, far colour and the sky's, phase and on.
fn distance_record(d: &DistanceFog, params: &FogParams) -> [[f32; 4]; 5] {
    [
        [d.start.max(params.far), d.far, d.height, d.sky_end.max(0.0)],
        [
            d.layers[0][0],
            d.layers[0][1],
            d.layers[1][0],
            d.layers[1][1],
        ],
        d.near_color.extend(d.light_scales[0].max(0.0)).to_array(),
        d.far_color
            .extend(d.light_scales[1].max(0.0) * params.sun_illuminance / std::f32::consts::TAU)
            .to_array(),
        [d.anisotropy.clamp(-0.95, 0.95), 1.0, 0.0, 0.0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_or_a_sharp_turn_drops_the_history() {
        // `continues` reads the view's direction from the projection's w row (`clip.w` is the
        // depth along it): a matrix with that row alone stands for a camera looking that way.
        let looking = |degrees: f32| {
            let way = Vec3::new(degrees.to_radians().sin(), 0.0, -degrees.to_radians().cos());
            Mat4::from_cols(
                glam::Vec4::new(1.0, 0.0, 0.0, way.x),
                glam::Vec4::new(0.0, 1.0, 0.0, way.y),
                glam::Vec4::new(0.0, 0.0, 1.0, way.z),
                glam::Vec4::W,
            )
        };
        let ahead = looking(0.0);
        assert!(continues(
            ahead,
            Vec3::ZERO,
            ahead,
            Vec3::new(0.0, 0.0, -0.5)
        ));
        assert!(continues(ahead, Vec3::ZERO, looking(10.0), Vec3::ZERO));
        assert!(!continues(ahead, Vec3::ZERO, looking(45.0), Vec3::ZERO));
        assert!(!continues(
            ahead,
            Vec3::ZERO,
            ahead,
            Vec3::new(5.0, 0.0, 0.0)
        ));
    }

    #[test]
    fn the_records_keep_the_shaders_layout() {
        assert_eq!(std::mem::size_of::<GpuFogBox>(), 96);
        assert_eq!(std::mem::size_of::<GpuFog>(), 480);
        assert_eq!(std::mem::offset_of!(GpuFog, distance), 384);
        assert_eq!(std::mem::offset_of!(GpuFog, tiles), 356);
        assert_eq!(std::mem::offset_of!(GpuFog, bound), 368);
        assert_eq!(std::mem::offset_of!(GpuFog, prev_view_proj), 240);
        assert_eq!(std::mem::offset_of!(GpuFog, last_exposure), 336);
        assert_eq!(std::mem::offset_of!(GpuFog, frame), 160);
        assert_eq!(std::mem::offset_of!(GpuFog, fog_lamps), 176);
        assert_eq!(std::mem::offset_of!(GpuFog, sky), 192);
        assert_eq!(std::mem::offset_of!(GpuFog, box_count), 200);
    }

    #[test]
    fn the_distance_fogs_closed_form_matches_its_integral() {
        let fog = DistanceFog {
            start: 200.0,
            far: 3000.0,
            height: 10.0,
            layers: [[4e-4, 0.002], [1e-4, 0.01]],
            near_color: Vec3::ONE,
            far_color: Vec3::ONE,
            light_scales: [1.0, 1.0],
            anisotropy: 0.6,
            sky_end: 0.0,
        };
        // Midpoint sums along rays up, level and down from a camera 30 m up.
        for y in [0.3f32, 0.05, 0.0, -0.01] {
            let direction = Vec3::new((1.0 - y * y).sqrt(), y, 0.0);
            let (from, to) = (200.0, 2500.0);
            let steps = 20_000;
            let ds = (to - from) / steps as f32;
            let sum: f32 = (0..steps)
                .map(|i| {
                    let h = 30.0 + direction.y * (from + (i as f32 + 0.5) * ds) - fog.height;
                    fog.layers
                        .iter()
                        .map(|l| l[0] * (-l[1] * h).exp())
                        .sum::<f32>()
                        * ds
                })
                .sum();
            let closed = fog.optical_depth(30.0, direction, from, to);
            assert!(
                (closed - sum).abs() < 2e-3 * sum,
                "{y}: {closed} against {sum}"
            );
        }
        // A thin ground layer seen from 200 m above it, looking down to the ground: each end's
        // exponent is large, the two of opposite signs (held apart, the fog was lost).
        let ground = DistanceFog {
            height: 0.0,
            layers: [[0.02, 0.5], [0.0, 0.0]],
            ..fog
        };
        let down = Vec3::new(0.8, -0.6, 0.0);
        let (from, to) = (100.0, 200.0 / 0.6);
        let steps = 20_000;
        let ds = f64::from(to - from) / f64::from(steps);
        let sum: f64 = (0..steps)
            .map(|i| {
                let s = f64::from(from) + (f64::from(i) + 0.5) * ds;
                0.02 * (-0.5 * (200.0 + f64::from(down.y) * s)).exp() * ds
            })
            .sum();
        let closed = f64::from(ground.optical_depth(200.0, down, from, to));
        assert!((closed - sum).abs() < 1e-3 * sum, "{closed} against {sum}");
        // A near-level ray to the sky (as far as `DISTANCE_FOG_SKY`): no jump where the closed form
        // gives way to the level one.
        let sky =
            |y: f32| fog.optical_depth(30.0, Vec3::new((1.0 - y * y).sqrt(), y, 0.0), 200.0, 1e6);
        let level = sky(0.0);
        for y in [1e-9f32, 1e-8, 1e-7, 5e-7] {
            let t = sky(y);
            assert!(t <= level && t > 0.4 * level, "{y}: {t} against {level}");
        }
        // Longer rays reach deeper, none without a density.
        assert!(
            fog.optical_depth(30.0, Vec3::X, 200.0, 900.0)
                > fog.optical_depth(30.0, Vec3::X, 200.0, 400.0)
        );
        assert_eq!(fog.optical_depth(30.0, Vec3::X, 400.0, 200.0), 0.0);
        let none = DistanceFog {
            layers: [[0.0, 0.01]; 2],
            ..fog
        };
        assert!(!none.active() && none.optical_depth(30.0, Vec3::X, 200.0, 900.0) == 0.0);
    }

    #[test]
    fn the_jitter_covers_the_froxel_evenly() {
        // Eight frames' offsets: within a half froxel each way, spread over both halves of each
        // axis, none repeated.
        let offsets: Vec<[f32; 3]> = (0..8).map(froxel_jitter).collect();
        for axis in 0..3 {
            assert!(offsets.iter().all(|o| o[axis].abs() <= 0.5));
            assert!(
                offsets.iter().any(|o| o[axis] < -0.1) && offsets.iter().any(|o| o[axis] > 0.1)
            );
        }
        for (i, a) in offsets.iter().enumerate() {
            assert!(offsets[i + 1..].iter().all(|b| a != b));
        }
    }
}
