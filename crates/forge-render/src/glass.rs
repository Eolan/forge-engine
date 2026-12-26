//! Clear glass drawn over the resolved scene (D-065's part 4, the owner's choice of 2026-10-18,
//! `shaders/glass.slang`): the panes of the windows whose rooms are built leave the visibility
//! pass, the resolve shades the room behind them, and the glass is laid over it, seen from the
//! street or from the room.
//!
//! The caller hands over the panes once ([`GlassPanes`]: triangles in the scene's frame, each
//! corner with its room's glow and its pane's id), moves or hides a pane by its id when the game
//! says ([`Glass::set_pane`], #325: a sash raised, a window smashed) and, every frame after the
//! sky's compose and the water,
//! [`Glass::draw`] declares two passes:
//! - `glass/requests`: the nearest pane at each pixel asks for its mirror ray, which
//!   [`crate::MeshletRenderer::trace_requested`] traces against the scene as it does the
//!   water's ([`RayRequests`]): the street in the windows from outside, the lit room from
//!   inside at night;
//! - `glass/draw`: every pane over what is behind it, premultiplied: the room dimmed by what the
//!   glass lets through, the sky in the mirror direction by the Fresnel term, the haze in front.
//!
//! The glass writes no depth (TAA reprojects the room through it by the room's own) and is not
//! in the ray-traced scene: the sun, the probes' rays and the mirror rays pass the windows.
//!
//! A scene that streams (#338) makes the glass with room instead ([`Glass::with_capacity`]) and
//! adds and removes its panes by sets as it runs ([`Glass::add_panes`], a cell's windows).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytemuck::{Pod, Zeroable};
use forge_gpu::{
    Buffer, BufferAccess, BufferDesc, BufferHandle, Device, FRAMES_IN_FLIGHT, FrameGraph,
    FrameSlot, GpuError, GraphBuffer, ImageAccess, ImageHandle, MemoryCategory, MemoryLocation,
    Pipeline, Result, ShaderCompiler, ShaderStage, TransientDesc, VertexPipelineDesc, vk,
};
use glam::{Mat4, Vec3, Vec4};

use crate::meshlet::RayRequests;
use crate::meshlet::dynamic::Ranges;
use crate::probes::ProbeLight;
use crate::sky::SkyFrame;
use crate::taa::HDR_FORMAT;

/// A pane corner's [`GlassPanes::lamp`] when its glow fades in by distance.
pub const NO_LAMP: u32 = u32::MAX;

/// The format of the ray requests (the water's).
const REQUEST_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;

/// The panes, as triangles: every three corners one, in the scene's frame.
#[derive(Clone, Debug, Default)]
pub struct GlassPanes {
    /// The corners, metres.
    pub positions: Vec<Vec3>,
    /// Each corner's unit normal (either side is drawn).
    pub normals: Vec<Vec3>,
    /// Each corner's room's glow seen through the pane when the room is lit, cd/m² (zero for a
    /// dark room): what the frame's lamps no longer light farther away ([`GlassLook::glow`]).
    pub glow: Vec<[f32; 3]>,
    /// Each corner's room's lamp (#284): an index into the lamps the frames light with
    /// ([`crate::MeshletScene::set_lamps`]) whose share the frame leaves unlit
    /// ([`Glass::set_unlit`]) lights the glow, so a room shows its glow exactly where the frame's
    /// lamps no longer light it; [`NO_LAMP`] (or none given) for a glow faded in by distance
    /// ([`GlassLook::glow`]).
    pub lamp: Vec<u32>,
    /// Each corner's pane (#325): the id, from 0, by which the host moves or hides it at run
    /// time ([`Glass::set_pane`]: a sash raised, a window smashed); none given, every corner is
    /// pane 0.
    pub pane: Vec<u32>,
    /// Each corner's sheer (D-080 step 2): 1 where a voile hangs behind its pane, across the
    /// whole of it, 0 for bare glass; a pane takes the greatest of its corners'. None given, no
    /// pane has one; they need the panes' ids ([`Self::pane`]). Whose windows have them is the
    /// scene's choice (a household's), not the pane's hash as the roller blinds are.
    pub sheer: Vec<f32>,
    /// Each corner's curtain (D-080 step 2): 0 where none is drawn, else 1 + k / 8 for a lined
    /// curtain of colour `k` (0 to 7, `CURTAIN_COLOURS` in `glass.slang`) drawn across the whole
    /// pane, as a household draws them for the night; a pane takes the greatest of its corners'.
    /// Opaque: from the street its room's lamp shows through it dimly, in its colour. None given,
    /// none is drawn; they need the panes' ids ([`Self::pane`]).
    pub curtain: Vec<f32>,
}

/// [`GlassPanes::curtain`]'s value for a curtain of colour `colour` (0 to 7) drawn.
pub fn drawn_curtain(colour: u8) -> f32 {
    1.0 + f32::from(colour % 8) / 8.0
}

impl GlassPanes {
    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.positions.len() / 3
    }

    /// Whether there is no pane.
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }
}

/// Room for pane sets a scene adds and removes as it runs (#338: a streamed cell's windows,
/// [`Glass::with_capacity`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlassCapacity {
    /// Corners over every set, three a triangle.
    pub corners: u32,
    /// Panes over every set.
    pub panes: u32,
    /// The lamps the sets' corners name ([`GlassPanes::lamp`]): one past the greatest index.
    pub lamps: u32,
}

/// A set of panes added as the scene runs ([`Glass::add_panes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PaneSetId(u32);

/// How the glass looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassLook {
    /// The share of the light the glass lets through besides what its surfaces reflect: a
    /// clean pane's absorption and its second surface.
    pub transmission: f32,
    /// The share reflected at normal incidence (Fresnel's F0), rising towards 1 at grazing
    /// angles.
    pub reflectance: f32,
    /// Metres from the camera over which a lit room's glow fades in on a pane without a room lamp
    /// ([`GlassPanes::glow`], [`GlassPanes::lamp`]),
    /// where the frame's lamps ([`crate::lamps::nearest`]) stop lighting the rooms.
    pub glow: [f32; 2],
    /// Whether the panes' sheers are drawn ([`GlassPanes::sheer`]; `r.glass.sheers`): off, every
    /// pane is bare glass, as before D-080's step 2.
    pub sheers: bool,
    /// Whether the curtains drawn for the night are ([`GlassPanes::curtain`]; `r.glass.curtains`).
    pub curtains: bool,
    /// Whether, without probes, a pane seen from the street mirrors what the street cubes hold
    /// and its cloths take their colour ([`GlassParams::cubes`]; `r.glass.cubes`, #464): off,
    /// the open sky along its mirror direction and on its cloths, as before.
    pub cubes: bool,
}

impl Default for GlassLook {
    fn default() -> Self {
        Self {
            transmission: 0.92,
            reflectance: 0.04,
            glow: [30.0, 60.0],
            sheers: true,
            curtains: true,
            cubes: true,
        }
    }
}

/// What a frame's glass needs.
#[derive(Clone, Copy, Debug)]
pub struct GlassParams {
    /// The drawing camera's view-projection, camera-relative (jitter included).
    pub view_proj: Mat4,
    /// The camera in the scene's frame.
    pub camera: Vec3,
    /// Pre-exposed luminance of a unit of the sky's table (the sun's illuminance times the
    /// exposure).
    pub sky_scale: f32,
    /// Pre-exposed units per cd/m².
    pub exposure: f32,
    /// Towards the sun, unit (#339's glints).
    pub sun: Vec3,
    /// The sun's pre-exposed illuminance through the air, per channel: 0 below the horizon and
    /// at night.
    pub sun_light: Vec3,
    /// Optional diffuse light probes (D-109): when bound, panes facing an enclosed room take
    /// the room's probes for their mirror term, haze veil, and blinds instead of the open sky.
    pub probes: Option<ProbeLight>,
    /// Without probes, the reflection cubes' light (D-108, [`crate::MeshletRenderer::cube_light`]):
    /// a pane seen from the street mirrors what the street cubes hold along its mirror direction,
    /// not the open sky (#464).
    pub cubes: Option<crate::CubeLight>,
    /// Without probes, the panes' light as the heights leave it (#465): what
    /// [`crate::MeshletRenderer::gather_pane_light`] returned for [`Glass::pane_light`] this
    /// frame. A pane's cloths take that share of the open sky's light, as the wall round it.
    pub pane_light: Option<BufferHandle>,
}

/// Must match `GlassVertex` in `glass.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GpuGlassVertex {
    position: [f32; 4],
    normal: [f32; 4],
    glow: [f32; 4],
}

/// Must match `GlassFrame` in `glass.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GpuGlassFrame {
    view_proj: [f32; 16],
    camera: [f32; 4],
    look: [f32; 4],
    sky_scale: f32,
    exposure: f32,
    depth: u32,
    unlit_count: u32,
    width: f32,
    height: f32,
    panes: u64,
    vertices: u64,
    sky: u64,
    sky_light: u64,
    unlit: u64,
    sun: [f32; 4],
    sun_light: [f32; 4],
    pane_heights: u64,
    probes: u64,
    order: u64,
    cubes: u64,
    pane_light: u64,
}

const _: () = assert!(std::mem::size_of::<GpuGlassFrame>() == 232);

/// The panes and their passes (D-065's part 4).
pub struct Glass {
    /// What a frame draws them with.
    pub look: GlassLook,
    vertices: Buffer,
    vertex_count: u32,
    requests: Pipeline,
    draw: Pipeline,
    /// Per frame slot: the frame's block, written by the CPU.
    frames: Vec<Buffer>,
    /// Per frame slot: the share of each lamp the frame leaves unlit ([`Self::set_unlit`]).
    unlit: Vec<Buffer>,
    /// How many lamps those hold: the panes' greatest lamp index and one.
    unlit_count: u32,
    /// Each pane's transform (#325): three rows of a 3 × 4 matrix from the corners as given to
    /// where they are drawn; all zero for a hidden pane.
    panes: Vec<[f32; 12]>,
    /// Per frame slot: the panes' transforms as that slot's frames read them.
    pane_buffers: Vec<Buffer>,
    /// Each triangle's middle as given and its pane, the row of its transform: what a frame
    /// sorts them by ([`back_to_front`]).
    centres: Vec<(Vec3, u32)>,
    /// Per frame slot: the triangles in the order that slot's frame draws them.
    orders: Vec<Buffer>,
    /// Each pane's lowest and highest corner as given (#339's blinds) and its sheer (D-080), when
    /// the panes have ids.
    heights: Option<Buffer>,
    /// Each pane's middle and outward normal as given (#465), when the panes have ids.
    places: Option<Buffer>,
    /// Each pane's share of the open sky's light, which the heights' pass averages into
    /// ([`Self::pane_light`], #465).
    light: Option<GraphBuffer>,
    /// The panes' edits so far, and per frame slot how many its buffer holds.
    edits: u64,
    written: Vec<AtomicU64>,
    /// With room ([`Self::with_capacity`], #338): the sets added.
    sets: Option<PaneSets>,
    /// Frames drawn so far.
    drawn: AtomicU64,
}

/// An added set's ranges: (first, count) of the corners and of the panes.
#[derive(Clone, Copy, Debug)]
struct PaneSet {
    corners: (u32, u32),
    panes: (u32, u32),
}

/// The sets of a glass with room (#338).
struct PaneSets {
    corners: Ranges,
    panes: Ranges,
    sets: Vec<Option<PaneSet>>,
    /// Whether each pane is a set's (the others are hidden and stay so).
    live: Vec<bool>,
    /// Sets removed, their ranges given back once frame `.0` is drawn.
    leaving: Vec<(u64, PaneSet)>,
}

impl PaneSets {
    /// One past the last corner a set in or leaving holds: the corners a frame draws.
    fn high(&self) -> u32 {
        self.sets
            .iter()
            .flatten()
            .chain(self.leaving.iter().map(|(_, s)| s))
            .map(|s| s.corners.0 + s.corners.1)
            .max()
            .unwrap_or(0)
    }
}

/// The identity as a pane's transform.
const PANE_IDENTITY: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// A pane's height span when the panes have no ids: far below, neither dirtied along its foot
/// nor blinded (#339), and no sheer.
const NO_SPAN: [f32; 4] = [-1e30, -1e30, 0.0, 0.0];

/// Bytes of a pane's entry in the heights' table: its span, its sheer and a spare.
const SPAN_BYTES: u64 = 16;
/// Bytes of a pane's place: its middle and its outward normal, a `float4` each.
const PLACE_BYTES: u64 = 32;
/// Bytes of a pane's light.
const LIGHT_BYTES: u64 = 16;

/// `panes`' corners as the shader reads them: pane `i` moved by transform `first + i`, its
/// condition that of key `key + i`.
fn gpu_corners(panes: &GlassPanes, first: u32, key: u32) -> Vec<GpuGlassVertex> {
    panes
        .positions
        .iter()
        .zip(&panes.normals)
        .zip(&panes.glow)
        .enumerate()
        .map(|(i, ((p, n), g))| {
            let pane = panes.pane.get(i).copied().unwrap_or(0);
            GpuGlassVertex {
                position: p.extend(f32::from_bits(key.wrapping_add(pane))).to_array(),
                normal: n.extend(f32::from_bits(first + pane)).to_array(),
                glow: [
                    g[0],
                    g[1],
                    g[2],
                    f32::from_bits(panes.lamp.get(i).copied().unwrap_or(NO_LAMP)),
                ],
            }
        })
        .collect()
}

/// Each of `panes`' triangles' middle as given and its pane, `first` and its id.
fn triangle_centres(panes: &GlassPanes, first: u32) -> Vec<(Vec3, u32)> {
    (0..panes.triangle_count())
        .map(|t| {
            let middle = panes.positions[3 * t..3 * t + 3].iter().sum::<Vec3>() / 3.0;
            (middle, first + panes.pane.get(3 * t).copied().unwrap_or(0))
        })
        .collect()
}

/// The first `count` triangles in the order a frame draws them from `camera`: farthest first,
/// by their middles (`centres`) moved as their panes are (`rows`, [`Glass::set_pane`]). The
/// panes blend over what is behind them, and a blend is not commutative: drawn as stored, a far
/// pane seen through a near one took the near one's reflection, haze and sheer down by what it
/// stops itself (D-080 step 2: a side window showed as a dark rectangle through a sheer).
fn back_to_front(
    centres: &[(Vec3, u32)],
    rows: &[[f32; 12]],
    camera: Vec3,
    count: usize,
) -> Vec<u32> {
    let far: Vec<f32> = centres[..count.min(centres.len())]
        .iter()
        .map(|&(c, pane)| {
            let p = c.extend(1.0);
            let r = rows.get(pane as usize).copied().unwrap_or([0.0; 12]);
            let row = |k: usize| Vec4::from_slice(&r[4 * k..4 * k + 4]).dot(p);
            Vec3::new(row(0), row(1), row(2)).distance_squared(camera)
        })
        .collect();
    let mut order: Vec<u32> = (0..far.len() as u32).collect();
    order.sort_by(|&a, &b| far[b as usize].total_cmp(&far[a as usize]));
    order
}

/// How many panes `panes` has: its greatest id and one.
fn panes_in(panes: &GlassPanes) -> u32 {
    panes.pane.iter().max().map_or(1, |&p| p + 1)
}

/// Each of `panes`' `count` panes' lowest and highest corner as given (#339's blinds), then its
/// sheer and its curtain ([`GlassPanes::sheer`], [`GlassPanes::curtain`], the greatest of its
/// corners').
fn pane_spans(panes: &GlassPanes, count: usize) -> Vec<[f32; 4]> {
    if panes.pane.is_empty() {
        return vec![NO_SPAN; count];
    }
    let mut spans = vec![[f32::MAX, f32::MIN, 0.0, 0.0]; count];
    for (i, (p, id)) in panes.positions.iter().zip(&panes.pane).enumerate() {
        let span = &mut spans[*id as usize];
        span[0] = span[0].min(p.y);
        span[1] = span[1].max(p.y);
        span[2] = span[2].max(panes.sheer.get(i).copied().unwrap_or(0.0));
        span[3] = span[3].max(panes.curtain.get(i).copied().unwrap_or(0.0));
    }
    spans
}

/// Each of `panes`' `count` panes' middle and outward normal as given (#465): the mean of its
/// corners and of their normals, a `float4` each; zero for a pane with no corner.
fn pane_places(panes: &GlassPanes, count: usize) -> Vec<[f32; 8]> {
    let mut sums = vec![(Vec3::ZERO, Vec3::ZERO, 0u32); count];
    for (i, (p, n)) in panes.positions.iter().zip(&panes.normals).enumerate() {
        let id = panes.pane.get(i).copied().unwrap_or(0) as usize;
        if let Some(sum) = sums.get_mut(id) {
            sum.0 += *p;
            sum.1 += *n;
            sum.2 += 1;
        }
    }
    sums.into_iter()
        .map(|(p, n, corners)| {
            let middle = if corners > 0 {
                p / corners as f32
            } else {
                Vec3::ZERO
            };
            let outward = n.normalize_or_zero();
            [
                middle.x, middle.y, middle.z, 0.0, outward.x, outward.y, outward.z, 0.0,
            ]
        })
        .collect()
}

impl Glass {
    /// Compiles the passes and uploads `panes`.
    pub fn new(device: &Arc<Device>, shaders: &ShaderCompiler, panes: &GlassPanes) -> Result<Self> {
        let corners = gpu_corners(panes, 0, 0);
        let unlit_count = panes
            .lamp
            .iter()
            .filter(|&&l| l != NO_LAMP)
            .max()
            .map_or(0, |&l| l + 1);
        let vertices = device.create_buffer_with_data(
            &corners,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            MemoryCategory::Geometry,
            "glass panes",
        )?;
        let pane_count = panes_in(panes) as usize;
        // Each pane's height span, for the blinds some panes have (#339): only when the host
        // gave the panes ids (one pane holding every corner has no span of its own).
        let heights = (pane_count > 1)
            .then(|| {
                device.create_buffer_with_data(
                    &pane_spans(panes, pane_count),
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                    MemoryCategory::Geometry,
                    "glass pane heights",
                )
            })
            .transpose()?;
        // Each pane's place and its light as the heights leave it (#465), with the ids too.
        let (places, light) = if pane_count > 1 {
            (
                Some(device.create_buffer_with_data(
                    &pane_places(panes, pane_count),
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                    MemoryCategory::Geometry,
                    "glass pane places",
                )?),
                Some(device.create_buffer_with_data(
                    &vec![[0.0f32; 4]; pane_count],
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                    MemoryCategory::Geometry,
                    "glass pane light",
                )?),
            )
        } else {
            (None, None)
        };
        Self::build(
            device,
            shaders,
            vertices,
            (corners.len() / 3 * 3) as u32,
            vec![PANE_IDENTITY; pane_count],
            triangle_centres(panes, 0),
            heights,
            places,
            light,
            unlit_count,
            None,
        )
    }

    /// Compiles the passes and makes room for pane sets the scene adds as it runs (#338,
    /// [`Self::add_panes`]); none at first.
    pub fn with_capacity(
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        capacity: GlassCapacity,
    ) -> Result<Self> {
        let gpu = |bytes: u64, name: &str| {
            device.create_buffer(BufferDesc {
                size: bytes.max(4),
                usage: vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
                location: MemoryLocation::GpuOnly,
                category: MemoryCategory::Geometry,
                name,
            })
        };
        let vertices = gpu(
            u64::from(capacity.corners) * std::mem::size_of::<GpuGlassVertex>() as u64,
            "glass panes",
        )?;
        let heights = gpu(u64::from(capacity.panes) * SPAN_BYTES, "glass pane heights")?;
        let places = gpu(u64::from(capacity.panes) * PLACE_BYTES, "glass pane places")?;
        // No frame yet in any pane's light.
        let light = device.create_buffer_with_data(
            &vec![[0.0f32; 4]; capacity.panes.max(1) as usize],
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryCategory::Geometry,
            "glass pane light",
        )?;
        Self::build(
            device,
            shaders,
            vertices,
            0,
            // A row past the panes, always zero: the pane the corners a set gave back are on.
            vec![[0.0; 12]; capacity.panes as usize + 1],
            vec![(Vec3::ZERO, capacity.panes); capacity.corners as usize / 3],
            Some(heights),
            Some(places),
            Some(light),
            capacity.lamps,
            Some(PaneSets {
                corners: Ranges::new(capacity.corners, 0),
                panes: Ranges::new(capacity.panes, 0),
                sets: Vec::new(),
                live: vec![false; capacity.panes as usize],
                leaving: Vec::new(),
            }),
        )
    }

    /// The passes and the frames' buffers about the panes' own.
    #[allow(clippy::too_many_arguments)]
    fn build(
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        vertices: Buffer,
        vertex_count: u32,
        pane_rows: Vec<[f32; 12]>,
        centres: Vec<(Vec3, u32)>,
        heights: Option<Buffer>,
        places: Option<Buffer>,
        light: Option<Buffer>,
        unlit_count: u32,
        sets: Option<PaneSets>,
    ) -> Result<Self> {
        let module = |entry: &str, stage, name: &str| -> Result<vk::ShaderModule> {
            device.create_shader_module(&shaders.compile("glass.slang", entry, stage)?, name)
        };
        let vertex = module("vert_main", ShaderStage::Vertex, "glass vertex")?;
        let request_fragment = module("request_main", ShaderStage::Fragment, "glass requests")?;
        let draw_fragment = module("draw_main", ShaderStage::Fragment, "glass draw")?;
        let push = std::mem::size_of::<u64>() as u32;
        let requests = device.create_vertex_pipeline(&VertexPipelineDesc {
            vertex: (vertex, "vert_main"),
            fragment: (request_fragment, "request_main"),
            color_formats: &[REQUEST_FORMAT, REQUEST_FORMAT],
            depth_format: Some(vk::Format::D32_SFLOAT),
            push_constant_bytes: push,
            cull_mode: vk::CullModeFlags::NONE,
            wireframe: false,
            // The panes' own depth: the nearest one's ray.
            depth_test: true,
            alpha_blend: false,
            premultiplied: false,
            name: "glass requests",
        });
        let draw = device.create_vertex_pipeline(&VertexPipelineDesc {
            vertex: (vertex, "vert_main"),
            fragment: (draw_fragment, "draw_main"),
            color_formats: &[HDR_FORMAT],
            depth_format: None,
            push_constant_bytes: push,
            cull_mode: vk::CullModeFlags::NONE,
            wireframe: false,
            depth_test: false,
            alpha_blend: true,
            premultiplied: true,
            name: "glass draw",
        });
        device.destroy_shader_module(vertex);
        device.destroy_shader_module(request_fragment);
        device.destroy_shader_module(draw_fragment);
        let unlit = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                let buffer = device.create_buffer(BufferDesc {
                    size: u64::from(unlit_count.max(4)) * 4,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("glass unlit lamps {i}"),
                })?;
                // Until a frame says otherwise, every lamp's light is the glow's.
                buffer.write(0, &vec![1.0_f32; unlit_count as usize]);
                Ok(buffer)
            })
            .collect::<Result<_>>()?;
        let pane_buffers = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                let buffer = device.create_buffer(BufferDesc {
                    size: (std::mem::size_of_val(pane_rows.as_slice()) as u64).max(48),
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("glass pane transforms {i}"),
                })?;
                buffer.write(0, &pane_rows);
                Ok(buffer)
            })
            .collect::<Result<_>>()?;
        let orders = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                device.create_buffer(BufferDesc {
                    size: (centres.len() as u64 * 4).max(4),
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("glass draw order {i}"),
                })
            })
            .collect::<Result<_>>()?;
        let frames = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                device.create_buffer(BufferDesc {
                    size: std::mem::size_of::<GpuGlassFrame>() as u64,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("glass frame {i}"),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            look: GlassLook::default(),
            vertices,
            vertex_count,
            requests: requests?,
            draw: draw?,
            frames,
            unlit,
            unlit_count,
            panes: pane_rows,
            pane_buffers,
            centres,
            orders,
            heights,
            places,
            light: light.map(GraphBuffer::new),
            edits: 0,
            written: (0..FRAMES_IN_FLIGHT).map(|_| AtomicU64::new(0)).collect(),
            sets,
            drawn: AtomicU64::new(0),
        })
    }

    /// How many pane ids: the greatest id in [`GlassPanes::pane`] and one, or with room
    /// ([`Self::with_capacity`]) its panes.
    pub fn pane_count(&self) -> u32 {
        self.sets
            .as_ref()
            .map_or(self.panes.len(), |s| s.live.len()) as u32
    }

    /// Adds `panes` as a set (#338: a streamed cell's windows), drawn from the next frame. Pane
    /// `i` of them ([`GlassPanes::pane`]) is [`Self::set_pane`]'s id [`Self::pane_of`]`(set, i)`
    /// and looks as pane `key + i` would (its condition, its blind: a set given the same key
    /// each time it comes back looks the same). Their lamps ([`GlassPanes::lamp`]) are indices
    /// into the frame's as [`Self::new`]'s are, up to [`GlassCapacity::lamps`]. Fails without
    /// room ([`Self::with_capacity`]) or when a corner lacks its normal or glow.
    pub fn add_panes(
        &mut self,
        device: &Arc<Device>,
        panes: &GlassPanes,
        key: u32,
    ) -> Result<PaneSetId> {
        self.retire(device)?;
        let sets = self.sets.as_mut().ok_or_else(|| {
            GpuError::Unsupported("pane sets need room first (`Glass::with_capacity`)".into())
        })?;
        let corner_count = (panes.positions.len() / 3 * 3) as u32;
        if panes.normals.len() < corner_count as usize || panes.glow.len() < corner_count as usize {
            return Err(GpuError::Unsupported(
                "a pane set's corners each need a normal and a glow".into(),
            ));
        }
        let full =
            |what: &str| GpuError::Unsupported(format!("the glass is out of room for {what}"));
        let pane_count = panes_in(panes);
        let first_corner = sets
            .corners
            .take(corner_count)
            .ok_or_else(|| full("corners"))?;
        let Some(first_pane) = sets.panes.take(pane_count) else {
            sets.corners.give(first_corner, corner_count);
            return Err(full("panes"));
        };
        let mut corners = gpu_corners(panes, first_pane, key);
        corners.truncate(corner_count as usize);
        let heights = self
            .heights
            .as_ref()
            .expect("a glass with room has its heights");
        let places = self
            .places
            .as_ref()
            .expect("a glass with room has its panes' places");
        let light = self
            .light
            .as_ref()
            .expect("a glass with room has its panes' light");
        let placed = pane_places(panes, pane_count as usize);
        // No frame yet in these panes' light: a pane id given again starts afresh.
        let unlit_yet = vec![[0.0f32; 4]; pane_count as usize];
        if let Err(e) = device.write_buffers_staged(&[
            (
                places,
                u64::from(first_pane) * PLACE_BYTES,
                bytemuck::cast_slice(&placed),
            ),
            (
                light,
                u64::from(first_pane) * LIGHT_BYTES,
                bytemuck::cast_slice(&unlit_yet),
            ),
            (
                &self.vertices,
                u64::from(first_corner) * std::mem::size_of::<GpuGlassVertex>() as u64,
                bytemuck::cast_slice(&corners),
            ),
            (
                heights,
                u64::from(first_pane) * SPAN_BYTES,
                bytemuck::cast_slice(&pane_spans(panes, pane_count as usize)),
            ),
        ]) {
            sets.corners.give(first_corner, corner_count);
            sets.panes.give(first_pane, pane_count);
            return Err(e);
        }
        for p in first_pane..first_pane + pane_count {
            self.panes[p as usize] = PANE_IDENTITY;
            sets.live[p as usize] = true;
        }
        let first_triangle = first_corner as usize / 3;
        for (t, centre) in triangle_centres(panes, first_pane).into_iter().enumerate() {
            self.centres[first_triangle + t] = centre;
        }
        self.edits += 1;
        let set = PaneSet {
            corners: (first_corner, corner_count),
            panes: (first_pane, pane_count),
        };
        let id = match sets.sets.iter().position(Option::is_none) {
            Some(free) => free,
            None => {
                sets.sets.push(None);
                sets.sets.len() - 1
            }
        };
        sets.sets[id] = Some(set);
        self.vertex_count = sets.high();
        Ok(PaneSetId(id as u32))
    }

    /// Removes set `id` (#338) from the next frame: its panes' ids ([`Self::pane_of`]) are no
    /// longer its own. Nothing for a set not in.
    pub fn remove_panes(&mut self, id: PaneSetId) {
        let Some(sets) = self.sets.as_mut() else {
            return;
        };
        let Some(set) = sets.sets.get_mut(id.0 as usize).and_then(Option::take) else {
            return;
        };
        for p in set.panes.0..set.panes.0 + set.panes.1 {
            self.panes[p as usize] = [0.0; 12];
            sets.live[p as usize] = false;
        }
        self.edits += 1;
        // Its ranges once no frame in flight draws them: hidden until then.
        let drawn = *self.drawn.get_mut();
        sets.leaving
            .push((drawn + FRAMES_IN_FLIGHT as u64 + 1, set));
    }

    /// The id [`Self::set_pane`] takes for pane `pane` of set `set` ([`GlassPanes::pane`]):
    /// `None` for a set not in or a pane past its own.
    pub fn pane_of(&self, set: PaneSetId, pane: u32) -> Option<u32> {
        let s = self.sets.as_ref()?.sets.get(set.0 as usize)?.as_ref()?;
        (pane < s.panes.1).then_some(s.panes.0 + pane)
    }

    /// Gives back the ranges of the sets removed that no frame draws any more, their corners
    /// first moved to the pane always hidden: a pane id given again must not move them.
    fn retire(&mut self, device: &Arc<Device>) -> Result<()> {
        let drawn = *self.drawn.get_mut();
        let Some(sets) = self.sets.as_mut() else {
            return Ok(());
        };
        let done: Vec<PaneSet> = sets
            .leaving
            .iter()
            .filter(|&&(at, _)| at <= drawn)
            .map(|&(_, set)| set)
            .collect();
        if done.is_empty() {
            return Ok(());
        }
        let hidden = GpuGlassVertex {
            position: [0.0; 4],
            normal: [0.0, 0.0, 0.0, f32::from_bits(sets.live.len() as u32)],
            glow: [0.0, 0.0, 0.0, f32::from_bits(NO_LAMP)],
        };
        let longest = done.iter().map(|s| s.corners.1).max().unwrap_or(0);
        let fill = vec![hidden; longest as usize];
        let size = std::mem::size_of::<GpuGlassVertex>() as u64;
        let writes: Vec<(&Buffer, u64, &[u8])> = done
            .iter()
            .map(|s| {
                (
                    &self.vertices,
                    u64::from(s.corners.0) * size,
                    bytemuck::cast_slice(&fill[..s.corners.1 as usize]),
                )
            })
            .collect();
        device.write_buffers_staged(&writes)?;
        sets.leaving.retain(|&(at, _)| at > drawn);
        for set in &done {
            let triangles =
                set.corners.0 as usize / 3..(set.corners.0 + set.corners.1) as usize / 3;
            self.centres[triangles].fill((Vec3::ZERO, sets.live.len() as u32));
        }
        for set in done {
            sets.corners.give(set.corners.0, set.corners.1);
            sets.panes.give(set.panes.0, set.panes.1);
        }
        self.vertex_count = sets.high();
        Ok(())
    }

    /// Moves pane `id` (#325) by `transform` from where its corners were given (the identity puts
    /// it back), or hides it (`None`: a window smashed). The next frames draw it so, its mirror
    /// rays and its glow following; an id past [`Self::pane_count`], or with room no set's,
    /// changes nothing.
    pub fn set_pane(&mut self, id: u32, transform: Option<Mat4>) {
        if let Some(sets) = &self.sets
            && !sets.live.get(id as usize).copied().unwrap_or(false)
        {
            return;
        }
        let Some(rows) = self.panes.get_mut(id as usize) else {
            return;
        };
        *rows = transform.map_or([0.0; 12], |m| {
            let r = m.transpose();
            let mut out = [0.0; 12];
            out[..4].copy_from_slice(&r.x_axis.to_array());
            out[4..8].copy_from_slice(&r.y_axis.to_array());
            out[8..].copy_from_slice(&r.z_axis.to_array());
            out
        });
        self.edits += 1;
    }

    /// The share of each lamp's light frame `slot` leaves unlit ([`crate::lamps::unlit`]), by
    /// the lamps' indices in the frame's list: a pane whose room's lamp it is
    /// ([`GlassPanes::lamp`]) glows with that share of its room's light. A pane's lamp past the
    /// end of `unlit` is taken as unlit.
    pub fn set_unlit(&self, slot: FrameSlot, unlit: &[f32]) {
        let mut shares = vec![1.0_f32; self.unlit_count as usize];
        for (s, &u) in shares.iter_mut().zip(unlit) {
            *s = u;
        }
        if !shares.is_empty() {
            self.unlit[slot.index].write(0, &shares);
        }
    }

    /// Triangles drawn.
    pub fn triangle_count(&self) -> u32 {
        self.vertex_count / 3
    }

    /// Bytes of the panes.
    pub fn bytes(&self) -> u64 {
        self.vertices.size() + self.heights.as_ref().map_or(0, Buffer::size)
    }

    /// The panes' transforms as this slot's frames read them: this slot's copy, written when
    /// edits came since it was.
    fn rows(&self, slot: FrameSlot) -> &Buffer {
        let panes = &self.pane_buffers[slot.index];
        if self.written[slot.index].load(Ordering::Relaxed) != self.edits {
            panes.write(0, &self.panes);
            self.written[slot.index].store(self.edits, Ordering::Relaxed);
        }
        panes
    }

    /// The panes as the heights' pass reads them and lights them this frame (#465,
    /// [`crate::MeshletRenderer::gather_pane_light`]); none without pane ids.
    pub fn pane_light(&self, slot: FrameSlot) -> Option<crate::height_light::PaneLightSource<'_>> {
        let (places, light) = (self.places.as_ref()?, self.light.as_ref()?);
        let count = (places.size() / PLACE_BYTES).min(light.size() / LIGHT_BYTES) as u32;
        (count > 0).then(|| crate::height_light::PaneLightSource {
            places: places.address(),
            rows: self.rows(slot).address(),
            light,
            count: count.min(self.panes.len() as u32),
        })
    }

    /// Declares the passes over `color` (the frame's HDR image, after the sky's compose and the
    /// water) against `depth` (the frame's): the nearest panes' mirror rays asked for, then
    /// every pane drawn. Returns the requests for
    /// [`crate::MeshletRenderer::trace_requested`].
    #[allow(clippy::too_many_arguments)]
    pub fn draw<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        sky: &SkyFrame,
        params: GlassParams,
        color: ImageHandle,
        depth: ImageHandle,
        extent: vk::Extent2D,
    ) -> RayRequests {
        let image = |name, format, usage, aspect| TransientDesc {
            name,
            width: extent.width,
            height: extent.height,
            format,
            usage: usage | vk::ImageUsageFlags::SAMPLED,
            aspect,
            mip_levels: 1,
        };
        let request = |name| {
            image(
                name,
                REQUEST_FORMAT,
                vk::ImageUsageFlags::COLOR_ATTACHMENT,
                vk::ImageAspectFlags::COLOR,
            )
        };
        let mirror = graph.transient(request("glass mirror ray requests"));
        let sun = graph.transient(request("glass shadow ray requests"));
        let glass_depth = graph.transient(image(
            "glass depth",
            vk::Format::D32_SFLOAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            vk::ImageAspectFlags::DEPTH,
        ));
        self.drawn.fetch_add(1, Ordering::Relaxed);
        let frame_buffer = &self.frames[slot.index];
        let panes = self.rows(slot);
        // The triangles farthest first, for the blend.
        let order = &self.orders[slot.index];
        let farthest_first = back_to_front(
            &self.centres,
            &self.panes,
            params.camera,
            self.vertex_count as usize / 3,
        );
        if !farthest_first.is_empty() {
            order.write(0, &farthest_first);
        }
        let cubes = params.cubes.filter(|_| self.look.cubes);
        let gpu = GpuGlassFrame {
            view_proj: params.view_proj.to_cols_array(),
            camera: params.camera.extend(0.0).to_array(),
            look: [
                self.look.transmission,
                self.look.reflectance,
                self.look.glow[0],
                self.look.glow[1],
            ],
            sky_scale: params.sky_scale,
            exposure: params.exposure,
            depth: 0,
            unlit_count: self.unlit_count,
            width: extent.width as f32,
            height: extent.height as f32,
            panes: panes.address(),
            vertices: self.vertices.address(),
            sky: sky.address(),
            sky_light: sky.light.address,
            unlit: self.unlit[slot.index].address(),
            sun: params
                .sun
                .extend(if self.look.sheers { 1.0 } else { 0.0 })
                .to_array(),
            sun_light: params
                .sun_light
                .extend(if self.look.curtains { 1.0 } else { 0.0 })
                .to_array(),
            pane_heights: self.heights.as_ref().map_or(0, Buffer::address),
            probes: params.probes.map_or(0, |p| p.address),
            order: order.address(),
            cubes: cubes.map_or(0, |c| c.set),
            pane_light: match (params.pane_light, self.light.as_ref()) {
                (Some(_), Some(light)) => light.address(),
                _ => 0,
            },
        };
        frame_buffer.write(0, &[gpu]);
        // The frame's depth by its sampled handle, known once the graph runs.
        let set_depth = move |resources: &forge_gpu::Resources<'_>| {
            frame_buffer.write(
                std::mem::offset_of!(GpuGlassFrame, depth) as u64,
                &[resources.sampled(depth).0],
            );
        };
        let fragment = vk::PipelineStageFlags2::FRAGMENT_SHADER;
        let count = self.vertex_count;
        let (requests, draw) = (&self.requests, &self.draw);
        let address = frame_buffer.address();
        graph
            .pass("glass/requests")
            .image(depth, ImageAccess::Sampled(fragment))
            .image(sky.light.table, ImageAccess::Sampled(fragment))
            .image(sky.aerial(), ImageAccess::Sampled(fragment))
            .buffer(sky.light.buffer, BufferAccess::ShaderRead(fragment))
            .image(mirror, ImageAccess::ColorAttachment)
            .image(sun, ImageAccess::ColorAttachment)
            .image(glass_depth, ImageAccess::DepthAttachment)
            .run(move |resources, commands| {
                set_depth(resources);
                let cleared = |image| {
                    vk::RenderingAttachmentInfo::default()
                        .image_view(resources.view(image))
                        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .load_op(vk::AttachmentLoadOp::CLEAR)
                        .store_op(vk::AttachmentStoreOp::STORE)
                        .clear_value(vk::ClearValue::default())
                };
                let attachments = [cleared(mirror), cleared(sun)];
                // Reversed-Z: cleared to the far plane.
                let depth_attachment = vk::RenderingAttachmentInfo::default()
                    .image_view(resources.view(glass_depth))
                    .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(vk::ClearValue::default());
                let info = vk::RenderingInfo::default()
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D::default(),
                        extent,
                    })
                    .layer_count(1)
                    .color_attachments(&attachments)
                    .depth_attachment(&depth_attachment);
                commands.begin_rendering(&info);
                commands.bind_pipeline(requests);
                commands.set_viewport_full(extent);
                commands.push_constants(requests, &address);
                commands.draw(count, 1);
                commands.end_rendering();
                Ok(())
            });
        let mut draw_pass = graph
            .pass("glass/draw")
            .image(depth, ImageAccess::Sampled(fragment))
            .image(sky.light.table, ImageAccess::Sampled(fragment))
            .image(sky.aerial(), ImageAccess::Sampled(fragment))
            .buffer(sky.light.buffer, BufferAccess::ShaderRead(fragment))
            .image(color, ImageAccess::ColorAttachment);
        if let Some(c) = cubes {
            draw_pass = draw_pass.image(c.atlas, ImageAccess::Sampled(fragment));
        }
        if let Some(light) = params.pane_light {
            draw_pass = draw_pass.buffer(light, BufferAccess::ShaderRead(fragment));
        }
        if let Some(p) = params.probes {
            draw_pass = draw_pass
                .buffer(p.data, BufferAccess::ShaderRead(fragment))
                .buffer(p.region, BufferAccess::ShaderRead(fragment))
                .with(|b| p.declare_tables(b, fragment))
                .image(p.irradiance, ImageAccess::Sampled(fragment))
                .image(p.distance, ImageAccess::Sampled(fragment));
        }
        draw_pass.run(move |resources, commands| {
            set_depth(resources);
            let attachments = [vk::RenderingAttachmentInfo::default()
                .image_view(resources.view(color))
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE)];
            let info = vk::RenderingInfo::default()
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D::default(),
                    extent,
                })
                .layer_count(1)
                .color_attachments(&attachments);
            commands.begin_rendering(&info);
            commands.bind_pipeline(draw);
            commands.set_viewport_full(extent);
            commands.push_constants(draw, &address);
            commands.draw(count, 1);
            commands.end_rendering();
            Ok(())
        });
        RayRequests {
            mirror,
            sun,
            depth: glass_depth,
            view_proj: params.view_proj,
            probe_base: params.probes.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #465: a pane's place is the mean of its corners and of their normals; a pane with no
    /// corner has none.
    #[test]
    fn a_pane_has_its_middle_and_its_outward_normal() {
        let panes = GlassPanes {
            positions: vec![
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(2.0, 1.0, 0.0),
                Vec3::new(1.0, 4.0, 0.0),
                Vec3::new(5.0, 0.0, 3.0),
                Vec3::new(5.0, 2.0, 3.0),
                Vec3::new(5.0, 1.0, 6.0),
            ],
            normals: vec![Vec3::Z, Vec3::Z, Vec3::Z, Vec3::X, Vec3::X, Vec3::X],
            pane: vec![0, 0, 0, 2, 2, 2],
            ..GlassPanes::default()
        };
        let places = pane_places(&panes, 3);
        assert_eq!(places[0], [1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        assert_eq!(places[1], [0.0; 8]);
        assert_eq!(places[2], [5.0, 1.0, 4.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    }

    /// D-080 step 2: a pane's entry holds its span, its sheer and its curtain, the greatest of
    /// its corners'; panes without ids have none.
    #[test]
    fn a_pane_carries_its_span_and_its_sheer() {
        let corner = |y: f32| Vec3::new(0.0, y, 0.0);
        let mut panes = GlassPanes {
            positions: vec![
                corner(1.0),
                corner(2.2),
                corner(1.0),
                corner(4.0),
                corner(5.0),
            ],
            pane: vec![0, 0, 0, 1, 1],
            sheer: vec![0.0, 1.0, 0.0],
            curtain: vec![0.0, 0.0, 0.0, drawn_curtain(3), 0.0],
            ..GlassPanes::default()
        };
        assert_eq!(
            pane_spans(&panes, 2),
            [[1.0, 2.2, 1.0, 0.0], [4.0, 5.0, 0.0, 1.375]]
        );
        panes.sheer.clear();
        panes.curtain.clear();
        assert_eq!(pane_spans(&panes, 2)[0], [1.0, 2.2, 0.0, 0.0]);
        // A colour past the palette's wraps round it.
        assert_eq!(drawn_curtain(9), drawn_curtain(1));
        panes.pane.clear();
        assert_eq!(pane_spans(&panes, 2), [NO_SPAN; 2]);
        assert_eq!(std::mem::size_of::<[f32; 4]>() as u64, SPAN_BYTES);
    }

    /// The panes are drawn farthest first, from wherever the camera stands, and a moved pane
    /// by where it is now.
    #[test]
    fn the_panes_are_drawn_farthest_first() {
        let at = |z: f32| {
            [
                Vec3::new(0.0, 0.0, z),
                Vec3::new(1.0, 0.0, z),
                Vec3::new(0.0, 1.0, z),
            ]
        };
        let panes = GlassPanes {
            positions: [at(2.0), at(8.0), at(5.0)].concat(),
            pane: vec![0, 0, 0, 1, 1, 1, 2, 2, 2],
            ..GlassPanes::default()
        };
        let centres = triangle_centres(&panes, 0);
        let mut rows = vec![PANE_IDENTITY; 3];
        let camera = Vec3::new(0.3, 0.3, 0.0);
        assert_eq!(back_to_front(&centres, &rows, camera, 3), [1, 2, 0]);
        assert_eq!(
            back_to_front(&centres, &rows, Vec3::new(0.3, 0.3, 10.0), 3),
            [0, 2, 1]
        );
        // The first two alone, as a frame that draws no more.
        assert_eq!(back_to_front(&centres, &rows, camera, 2), [1, 0]);
        // The nearest pane moved 20 m away is drawn first.
        rows[0][11] = 20.0;
        assert_eq!(back_to_front(&centres, &rows, camera, 3), [0, 1, 2]);
    }
}
