//! Diffuse light from probes updated by ray queries (issue #53, D-008's T1 tier,
//! `shaders/probes.slang`): DDGI after Majercik et al. 2019 and 2021, written from the papers.
//!
//! Cascades of probes follow the camera, each twice as coarse as the one before. Every probe
//! keeps two octahedral maps in an atlas: the irradiance its rays measured (6 × 6 texels) and
//! the mean and mean square of the distance to what they met (14 × 14), each with a
//! one-texel border for bilinear filtering. Three graph passes a frame, after the sky's tables
//! and before the resolve:
//! - `gi/probe rays`: every probe's rays against the scene's TLAS, a thread per ray. Hits are
//!   lit by the sun (a shadow ray) and by the probes as the frame before left them, so the
//!   light bounces once more every frame; misses take the sky-view table.
//! - `gi/probe state`: from the 32 rays whose directions never change, each probe moves out
//!   of walls and away from surfaces it nearly touches, and turns inactive where it is inside
//!   something or has nothing within a cell of it.
//! - `gi/probe blend`: the other rays blended into the maps, keeping `hysteresis` of what
//!   they held; a probe new to its cascade (it scrolled in) starts from its first rays.
//!
//! A settled probe (past its first eight updates) traces and blends every
//! [`ProbeParams::cadence`] frames, on its turn (issue #103).
//!
//! Rooms near the camera have probe grids of their own (D-078, [`ProbeParams::rooms`],
//! `rooms.rs`): their probes take a pool after the cascades' rows, update every frame, and light
//! their rooms' surfaces alone; the cascades' probes standing in such a room retire.
//!
//! The resolve then lights every pixel's diffuse side with the probes around it
//! ([`crate::AmbientLight::probes`]) instead of the open sky's irradiance.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use forge_gpu::{
    Buffer, BufferAccess, BufferDesc, BufferHandle, ComputePipelineDesc, Device, FRAMES_IN_FLIGHT,
    FrameGraph, FrameSlot, GraphBuffer, GraphImage, ImageAccess, ImageDesc, ImageHandle,
    MemoryCategory, MemoryLocation, Pipeline, QueueKind, Result, ShaderCompiler, ShaderStage, vk,
};
use glam::{IVec3, Mat3, Quat, Vec3};

use crate::meshlet::MoversFrame;
use crate::sky::SkyLight;

mod far_rooms;
mod regions;
mod rooms;

use far_rooms::FarRoom;
use regions::{REGION_CELL, RegionStore, TOP_CELL, ordered};
pub use regions::{RegionCapacity, RegionSetId};
pub use rooms::RoomGridParams;
use rooms::{RoomGrids, room_hash};

/// Most cascades (`PROBE_MAX_CASCADES` in `probes.slang`).
pub const MAX_CASCADES: usize = 6;
/// Rays per probe whose directions never change (`PROBE_FIXED_RAYS`).
const FIXED_RAYS: u32 = 32;
/// Most rays per probe (`PROBE_MAX_RAYS`).
const MAX_RAYS: u32 = 256;
/// Texels a side of a probe's maps with their borders (`IRRADIANCE_TILE`, `DISTANCE_TILE`).
const IRRADIANCE_TILE: u32 = 8;
const DISTANCE_TILE: u32 = 16;
/// Rays a workgroup of `gi/probe rays` (`PROBE_TRACE_GROUP` in `meshlet.slang`).
const TRACE_GROUP: u32 = 64;
/// Workgroups along one dimension of a dispatch (the shaders spread probes over two).
const MAX_GROUPS: u32 = 65535;
/// The probes' updates on the frame after a reset (#320): the sun's light, then seven bounces.
/// A whitewashed room lit through its window, on its first frame against its twentieth: 15 % of
/// its light with one round, 62 % with three, 85 % with six, 91 % with eight (the village's room
/// and hall, the same at a fixed exposure); about 1.4 ms a round, on that frame alone.
const RESET_ROUNDS: u32 = 8;
/// `probe_data`'s w for an inactive probe (`PROBE_INACTIVE`).
const PROBE_INACTIVE: f32 = 1.0;

/// Mirrors `ProbeCascade` in `probes.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuCascade {
    origin: [i32; 3],
    spacing: f32,
    previous: [i32; 3],
    pad: u32,
    counts: [u32; 3],
    first_row: u32,
}

/// Mirrors `ProbeField` in `probes.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuProbeField {
    rotation: [[f32; 4]; 3],
    cascades: [GpuCascade; MAX_CASCADES],
    atlas_row: u32,
    atlas_pad: [u32; 2],
    cascade_count: u32,
    camera: [f32; 3],
    rays: u32,
    ray_data: u64,
    probe_data: u64,
    irradiance_image: u32,
    distance_image: u32,
    irradiance_storage: u32,
    distance_storage: u32,
    irradiance_texel: [f32; 2],
    distance_texel: [f32; 2],
    hysteresis: f32,
    settled_hysteresis: f32,
    cadence: u32,
    phase: u32,
    probe_region: u64,
    region_volumes: u64,
    region_cells: u64,
    region_indices: u64,
    region_sets: u64,
    region_top: u64,
    region_top_list: u64,
    region_splits: u64,
    region_cell: f32,
    region_top_cell: f32,
    region_top_mask: u32,
    region_count: u32,
    far_room_sky: f32,
    sample_bias: [f32; 2],
    region_pad: u32,
    room_slots: u64,
    room_grids: u64,
    room_table: u64,
    room_first: u32,
    room_mask: u32,
    room_count: u32,
    room_rays: u32,
    far_mask: u32,
    /// The far rooms' lamps' light, lux in the table, to the resolve's units: 1 over the sun's
    /// illuminance (#363).
    far_lamp_scale: f32,
    far_table: u64,
    /// Where the finest cascade stands ([`Probes::set_focus`]).
    focus: [f32; 3],
    /// The probe debug view ([`Probes::set_debug`]): 0 off.
    debug_mode: u32,
    /// D-097's first step (#388): each settled probe's rays' hits as first traced, relit every
    /// frame without a ray (`BakedHit` in `probes.slang`); 0: the rays traced every frame.
    baked: u64,
    /// Each probe's last update's record for the debug view; 0 unless `debug_mode`.
    debug: u64,
}

const _: () = assert!(std::mem::size_of::<GpuProbeField>() == 616);

/// Bytes of a probe ray's baked hit (`BakedHit` in `probes.slang`).
const BAKED_HIT_BYTES: u64 = 64;

/// `REGION_NONE` in `probes.slang`: a probe in a recess or a doorway, no region's.
const REGION_NONE: u32 = u32::MAX;

/// Boxes of region sets added or removed whose probes one frame wakes, at most (#338): the rest
/// wait for the next.
const MAX_WAKE_BOXES: usize = 64;

/// Mirrors `WakeRegionsPush` in `probe_update.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WakeRegionsPush {
    field: u64,
    boxes: u64,
    count: u32,
    probes: u32,
}

/// What a region volume is (D-068, `RegionVolume` in `probes.slang`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    /// A room, a hall: its probes light its surfaces.
    Room,
    /// A window's inner reveal, from the glass to the room: its room's surfaces, and no probe of
    /// any region stands in it.
    Recess,
    /// A doorway between two regions: across it, the light goes from one side's probes to the
    /// other's; no probe of any region stands in it.
    Doorway,
    /// A house's body outside its rooms (its walls, its slabs), last of all: a surface there is
    /// lit by every probe, as without regions (a face whose point 2 cm off it missed its room's
    /// outline: a corner, a ceiling's edge), and no probe of any region stands in it.
    Solid,
    /// Outside, before a house's openings (#430): `region` the outside's, `other` the house's
    /// own region, which its lamps list, so that the light of its lit rooms reaches the street
    /// through its doors and windows. Only the lamps' lookup reads it (`region_open_thrown` in
    /// `probes.slang`); [`region_at`] and the probes pass it by.
    Throw,
}

/// A volume of a scene that knows its rooms (D-068): a prism over a convex quadrilateral, in the
/// scene frame (the probes', [`Probes::update`]'s `camera`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionVolume {
    /// Its outline, x and z in the scene frame, either way round; a doorway's first two corners
    /// on `region`'s side, its last two on `other`'s.
    pub corners: [glam::Vec2; 4],
    /// Its floor and its ceiling, metres in the scene frame.
    pub floor: f32,
    /// See `floor`.
    pub ceiling: f32,
    /// Its region, 1 and up (0 is outside): a doorway's side of its first two corners.
    pub region: u32,
    /// A doorway's other side (0: outside); else `region`.
    pub other: u32,
    /// What it is.
    pub kind: RegionKind,
}

/// What [`region_at`] finds at a point (`RegionHit` in `probes.slang`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionHit {
    /// The volume's kind; outside every volume, a room's.
    pub kind: RegionKind,
    /// Its region (0 outside): on a doorway, the side its ramp starts from.
    pub region: u32,
    /// A doorway's other side; else `region`.
    pub other: u32,
    /// How far across a doorway the point stands, 0 on `region`'s side to 1 on `other`'s;
    /// else 0.
    pub ramp: f32,
}

impl RegionHit {
    /// How much region `region`'s probes count at the point (the lookup's `share`): fully in
    /// their own room, across a doorway as far as the point stands towards their side, else
    /// not at all.
    pub fn share(&self, region: u32) -> f32 {
        if region == self.region {
            1.0 - self.ramp
        } else if region == self.other {
            self.ramp
        } else {
            0.0
        }
    }
}

/// The region at `p` (scene frame) among `volumes`, as the probes' lookup finds it
/// (`region_at` in `probes.slang`, for tests and tools): the first volume holding it in the
/// lookup's order, recesses and doorways, then rooms, then the houses' bodies; outside them
/// all, region 0. A throw ([`RegionKind::Throw`]) is passed by.
pub fn region_at(volumes: &[RegionVolume], p: Vec3) -> RegionHit {
    let xz = glam::Vec2::new(p.x, p.z);
    for v in ordered(volumes) {
        if v.kind == 4 || p.y < v.floor || p.y > v.ceiling {
            continue;
        }
        let c = v.corners.map(glam::Vec2::from);
        let inside = (0..4).all(|k| {
            let e = c[(k + 1) % 4] - c[k];
            let d = xz - c[k];
            e.x * d.y - e.y * d.x >= 0.0
        });
        if !inside {
            continue;
        }
        let kind = match v.kind {
            0 => RegionKind::Room,
            1 => RegionKind::Recess,
            2 => RegionKind::Doorway,
            _ => RegionKind::Solid,
        };
        let ramp = if kind == RegionKind::Doorway {
            let e = c[1] - c[0];
            let across = glam::Vec2::new(-e.y, e.x).normalize();
            let depth = (c[3] - c[0]).dot(across);
            ((xz - c[0]).dot(across) / depth.max(1e-4)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        return RegionHit {
            kind,
            region: v.region,
            other: v.other,
            ramp,
        };
    }
    RegionHit {
        kind: RegionKind::Room,
        region: 0,
        other: 0,
        ramp: 0.0,
    }
}

/// The house whose lamps light `p` (scene frame) through its openings, among `volumes` (#430,
/// `region_open_thrown` in `probes.slang`, for tests and tools): the `other` of the first throw
/// holding it, where [`region_at`] finds it outside.
pub fn region_thrown(volumes: &[RegionVolume], p: Vec3) -> Option<u32> {
    let hit = region_at(volumes, p);
    if hit.region != 0 || hit.kind == RegionKind::Solid {
        return None;
    }
    let xz = glam::Vec2::new(p.x, p.z);
    volumes
        .iter()
        .filter(|v| v.kind == RegionKind::Throw && p.y >= v.floor && p.y <= v.ceiling)
        .find(|v| {
            let c = v.corners;
            let sign = if regions::turned(v) { -1.0 } else { 1.0 };
            (0..4).all(|k| {
                let e = c[(k + 1) % 4] - c[k];
                let d = xz - c[k];
                sign * (e.x * d.y - e.y * d.x) >= 0.0
            })
        })
        .map(|v| v.other)
}

/// Mirrors `ProbeTracePush` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TracePush {
    frame: u64,
    field: u64,
    sky: u64,
    probe_count: u32,
    /// 1 on the first update after a reset: no probe has measured anything yet.
    first_update: u32,
    /// 1: the rays meet the movers ([`ProbeParams::movers`]).
    movers: u32,
    /// The clouds' shadow map's sampled index (#145, #422), or `u32::MAX`: none.
    cloud_shadow: u32,
    pad: [u32; 2],
    /// Its first corner (world x, z), 1 / the metres it spans.
    cloud_frame: [f32; 4],
}

/// Mirrors `FarPush` in `probe_update.slang` (#356).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FarPush {
    field: u64,
    rooms: u64,
    windows: u64,
    sky: u64,
    sun: [f32; 3],
    sun_luma: f32,
    daylight: f32,
    count: u32,
    /// 1 with [`ProbeParams::far_room_lamps`] (the rooms' sums carry its factors), 0 without (#363).
    lamps: f32,
    pad: u32,
}

/// Mirrors `FarRoom` in `probe_update.slang`: a far room's windows (`count` from `first` in the
/// windows' buffer), its walls', floor's and ceiling's area (m²), its entry in the table and
/// its lamps that are on, lumens per channel (#363, [`crate::lamps::room_lumens`]).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuFarRoom {
    first: u32,
    count: u32,
    surface: f32,
    slot: u32,
    lamps: [f32; 3],
    pad: u32,
}

/// Mirrors `FarWindow` in `probe_update.slang`: the way it faces (x, z) and its area (m²).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuFarWindow {
    normal: [f32; 2],
    area: f32,
    pad: u32,
}

/// The far rooms flattened for the GPU (#356): the rooms, their windows and the table's entries.
type FarFlat = (Vec<GpuFarRoom>, Vec<GpuFarWindow>, Vec<[u32; 4]>, Vec<u32>);

/// The far rooms' daylight's buffers (#356), per frame slot: the rooms, their windows and the
/// table the probe lookup reads (a region and its share's bits; region 0 an empty entry).
struct FarBuffers {
    rooms: Vec<Buffer>,
    windows: Vec<Buffer>,
    table: Vec<GraphBuffer>,
    /// What they hold at most: rooms, windows, and the table's entries (a power of two, at least
    /// twice the rooms, so that it stays at most half full).
    capacity: [u32; 3],
    /// The store's far rooms flattened, kept until its sets change: the rooms, their windows and
    /// the table's keys (each with the fixed share until the pass writes its room's).
    flat: Option<FarFlat>,
    /// Each slot's buffers hold `flat` (the pass rewrites the shares every frame).
    written: [bool; FRAMES_IN_FLIGHT],
    /// Each slot's rooms hold `flat`'s lamps (#363): they change as the camera moves past the
    /// frame's lamps, and only the rooms are written again then.
    lamps_written: [bool; FRAMES_IN_FLIGHT],
}

impl FarBuffers {
    /// Room for a region store of `volumes` volumes: a room and a window are a volume each.
    fn new(device: &Arc<Device>, volumes: u32) -> Result<Self> {
        let volumes = volumes.max(1);
        let entries = (2 * volumes).next_power_of_two();
        let make = |bytes: u64, name: String| {
            device.create_buffer(BufferDesc {
                size: bytes,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                location: MemoryLocation::CpuToGpu,
                category: MemoryCategory::Frame,
                name: &name,
            })
        };
        let records = u64::from(volumes) * std::mem::size_of::<GpuFarRoom>() as u64;
        let window_records = u64::from(volumes) * std::mem::size_of::<GpuFarWindow>() as u64;
        Ok(Self {
            rooms: (0..FRAMES_IN_FLIGHT)
                .map(|i| make(records, format!("far rooms {i}")))
                .collect::<Result<_>>()?,
            windows: (0..FRAMES_IN_FLIGHT)
                .map(|i| make(window_records, format!("far rooms' windows {i}")))
                .collect::<Result<_>>()?,
            table: (0..FRAMES_IN_FLIGHT)
                .map(|i| make(u64::from(entries) * 16, format!("far rooms' table {i}")))
                .map(|b| b.map(GraphBuffer::new))
                .collect::<Result<_>>()?,
            capacity: [volumes, volumes, entries],
            flat: None,
            written: [false; FRAMES_IN_FLIGHT],
            lamps_written: [false; FRAMES_IN_FLIGHT],
        })
    }

    /// The region store's sets changed, or the rooms' lamps: flattened and written again.
    fn invalidate(&mut self) {
        self.flat = None;
        self.written = [false; FRAMES_IN_FLIGHT];
    }

    /// The rooms' lamps changed (#363): each record's taken from `lumens` (lumens per channel by
    /// region), the rooms written again into each slot, not the windows nor the table.
    fn set_lamps(&mut self, lumens: &std::collections::BTreeMap<u32, [f32; 3]>) {
        if let Some((rooms, _, _, regions)) = self.flat.as_mut() {
            for (room, region) in rooms.iter_mut().zip(regions.iter()) {
                room.lamps = lumens.get(region).copied().unwrap_or_default();
            }
        }
        self.lamps_written = [false; FRAMES_IN_FLIGHT];
    }

    /// `rooms` flattened into the buffers' records, as many as they hold, with `fixed` the share
    /// every entry starts with and `lamps` each room's lamps that are on (lumens per channel).
    fn flatten<'a>(
        &self,
        rooms: impl Iterator<Item = &'a FarRoom>,
        fixed: f32,
        lamps: &std::collections::BTreeMap<u32, [f32; 3]>,
    ) -> FarFlat {
        let [room_room, window_room, entries] = self.capacity;
        let mask = entries - 1;
        let mut records: Vec<GpuFarRoom> = Vec::new();
        let mut windows: Vec<GpuFarWindow> = Vec::new();
        let mut table = vec![[0_u32; 4]; entries as usize];
        let mut regions = Vec::new();
        for room in rooms {
            if records.len() as u32 >= room_room
                || (windows.len() + room.windows.len()) as u32 > window_room
            {
                break;
            }
            let mut at = room_hash(room.region, mask);
            while table[at as usize][0] != 0 && table[at as usize][0] != room.region {
                at = (at + 1) & mask;
            }
            if table[at as usize][0] == room.region {
                continue;
            }
            table[at as usize] = [room.region, fixed.to_bits(), 0, 0];
            records.push(GpuFarRoom {
                first: windows.len() as u32,
                count: room.windows.len() as u32,
                surface: room.surface,
                slot: at,
                lamps: lamps.get(&room.region).copied().unwrap_or_default(),
                pad: 0,
            });
            regions.push(room.region);
            windows.extend(room.windows.iter().map(|w| GpuFarWindow {
                normal: w.normal.to_array(),
                area: w.area,
                pad: 0,
            }));
        }
        (records, windows, table, regions)
    }
}

/// Mirrors `WakePush` in `probe_update.slang` (#79).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WakePush {
    field: u64,
    now: u64,
    before: u64,
    count: u32,
    cascades: u32,
    origin_cell: [i32; 4],
    origin_local: [f32; 4],
}

/// Mirrors `Push` in `probe_update.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UpdatePush {
    field: u64,
    probe_count: u32,
    pad: u32,
}

/// The probes' layout and update.
#[derive(Clone, Copy, Debug)]
pub struct ProbeParams {
    /// Probes per cascade along x, y (up) and z, each even.
    pub counts: [u32; 3],
    /// The finest cascade's own counts, when it reaches farther than the others (#353): a room as
    /// long as a hall kept in the room-sized cascade. `None`: `counts`.
    pub finest_counts: Option<[u32; 3]>,
    /// Cascades, each twice as coarse as the one before (at most [`MAX_CASCADES`]).
    pub cascades: u32,
    /// Metres between the finest cascade's probes.
    pub spacing: f32,
    /// Rays per probe and frame, the first 32 with fixed directions (64 to 256).
    pub rays: u32,
    /// Share of the maps an update keeps: 0.97 lets a change settle in about 30 updates.
    pub hysteresis: f32,
    /// A settled probe (one that has stopped moving, after its first eight updates) updates
    /// every `cadence` frames, on its turn, keeping `hysteresis^cadence` so a change settles
    /// in the same time (issue #103). New and young probes update every frame. 1: every probe
    /// every frame.
    pub cadence: u32,
    /// Whether the probes' rays meet the movers (#79), and the probes they enter settle again.
    /// Off by default (#299): reading this frame's movers made the probes, on the compute queue,
    /// wait for their upload on the graphics queue, and the village with 23 walkers took
    /// 0.65 ms more a frame (6.58 against 7.18 ms; the serial frame the same with or without
    /// them). The movers keep their sun and lamp shadows and their reflections; only the
    /// probes' diffuse light does not see them.
    pub movers: bool,
    /// The share of the open sky's luminance a room takes where no room-sized cascade covers it
    /// and none of its region's probes stands among a coarser cascade's eight (#321), and, with
    /// room grids ([`Self::rooms`]), wherever no room-sized cascade covers it (#354): what its
    /// windows let in, a daylight factor. 0.06 matched the village's rooms against their own
    /// cascade probes; against its grids the village takes 0.2 (D-078, #356). Deep rooms behind
    /// small windows want less, shallow rooms with wide ones more (`--probe-far-sky`, the
    /// scene's look).
    pub far_room_sky: f32,
    /// Where a surface's point is looked up among the probes, off the surface: this share of its
    /// normal and of the way to the viewer, times 0.225 of the cascade's spacing (the 2021 paper's
    /// bias, so the visibility test does not sit on the surface's own shadow boundary). (0.2, 0.8)
    /// by default. The viewer's share moves the point as the camera moves (#351 tests whether
    /// that steps a face's light while walking, `--probe-bias`).
    pub sample_bias: [f32; 2],
    /// Rooms lit by probe grids of their own (D-078, [`RoomGridParams`]): the rooms of the
    /// scene's regions near the camera. None: the cascades light every room.
    pub rooms: Option<RoomGridParams>,
    /// The far rooms' daylight (#356, `far_rooms`): where set, a room with windows beyond the
    /// room grids takes its windows' share of the open sky this frame, this factor (what bounces
    /// round a room, set against the grids) times their daylight over its surfaces, in place of
    /// [`Self::far_room_sky`], which rooms without windows keep. None: every far room takes
    /// `far_room_sky`.
    pub far_room_daylight: Option<f32>,
    /// The far rooms' lamps (#363): where set, with [`Self::far_room_daylight`], a far room with
    /// windows takes its lamps' light round its walls: `[bounce, unlit]`, their lumens over its
    /// surfaces times `bounce` (what bounces round the room, set against the grids) and times
    /// `unlit` for the share of each the frame does not light (its direct light on the walls, past
    /// the frame's lamps) ([`Probes::set_room_lamps`]). At night a lit room's grid gave it
    /// whole and its windows dimmed past the grids. None: no lamps' light.
    pub far_room_lamps: Option<[f32; 2]>,
}

impl Default for ProbeParams {
    /// The city's: 24 × 12 × 24 probes in five cascades 4, 8, 16, 32 and 64 m apart (the
    /// finest reaches 40 m around the camera, the coarsest 640 m), 128 rays each, the settled
    /// ones every other frame (issue #103: the south view 2.03 → 1.81 ms).
    fn default() -> Self {
        Self {
            counts: [24, 12, 24],
            finest_counts: None,
            cascades: 5,
            spacing: 4.0,
            rays: 128,
            hysteresis: 0.97,
            cadence: 2,
            movers: false,
            far_room_sky: 0.06,
            sample_bias: [0.2, 0.8],
            rooms: None,
            far_room_daylight: None,
            far_room_lamps: None,
        }
    }
}

impl ProbeParams {
    /// Cascade `c`'s probes along x, y and z.
    pub fn cascade_counts(&self, c: u32) -> [u32; 3] {
        match self.finest_counts {
            Some(counts) if c == 0 => counts,
            _ => self.counts,
        }
    }

    /// Probes a row of the atlases: the widest cascade's x × y. A narrower cascade leaves the
    /// rest of its rows unused (`ProbeSlot::unused`).
    fn atlas_row(&self) -> u32 {
        (0..self.cascades)
            .map(|c| {
                let n = self.cascade_counts(c);
                n[0] * n[1]
            })
            .max()
            .unwrap_or(0)
    }

    /// The atlases' first row of cascade `c`: a row per z of every cascade before it.
    fn first_row(&self, c: u32) -> u32 {
        (0..c).map(|c| self.cascade_counts(c)[2]).sum()
    }

    /// Probe slots in all the cascades, the unused ones of narrower cascades included.
    pub fn cascade_probes(&self) -> u32 {
        self.atlas_row() * self.first_row(self.cascades)
    }

    /// The atlases' rows of the room grids' pool (D-078), after the cascades'.
    fn room_rows(&self) -> u32 {
        self.rooms
            .map_or(0, |r| r.probes.div_ceil(self.atlas_row().max(1)))
    }

    /// Probe slots in all: the cascades', then the room grids' pool.
    pub fn probe_count(&self) -> u32 {
        self.atlas_row() * (self.first_row(self.cascades) + self.room_rows())
    }

    /// The atlas of maps `tile` texels a side: a row of x × y tiles per z of every cascade, then
    /// the room grids' rows.
    fn atlas_size(&self, tile: u32) -> [u32; 2] {
        [
            self.atlas_row() * tile,
            (self.first_row(self.cascades) + self.room_rows()) * tile,
        ]
    }
}

/// What the resolve reads of this frame's probes (see [`crate::AmbientLight`]).
#[derive(Clone, Copy, Debug)]
pub struct ProbeLight {
    /// The frame's `ProbeField` (`probes.slang`).
    pub(crate) address: u64,
    pub(crate) data: BufferHandle,
    /// Each probe's region (D-068).
    pub(crate) region: BufferHandle,
    /// This frame's rays as traced (`FORGE_HASH_RESOLVE` hashes them, #439).
    pub(crate) rays: BufferHandle,
    pub(crate) irradiance: ImageHandle,
    pub(crate) distance: ImageHandle,
    /// The far rooms' table this frame (#356), which the lookup reads where a room is far.
    pub(crate) far: Option<BufferHandle>,
    /// The probe debug view's records ([`Probes::set_debug`]), which the resolve's view reads.
    pub(crate) debug: Option<BufferHandle>,
}

impl ProbeLight {
    /// Declares the buffers a pass that looks the probes up at `stages` may read beyond the
    /// field's own, where the frame has them: the far rooms' table (#356) and the debug view's
    /// records ([`Probes::set_debug`]).
    pub(crate) fn declare_tables<'b, 'f>(
        &self,
        builder: forge_gpu::PassBuilder<'b, 'f>,
        stages: vk::PipelineStageFlags2,
    ) -> forge_gpu::PassBuilder<'b, 'f> {
        let builder = match self.far {
            Some(table) => builder.buffer(table, BufferAccess::ShaderRead(stages)),
            None => builder,
        };
        match self.debug {
            Some(records) => builder.buffer(records, BufferAccess::ShaderRead(stages)),
            None => builder,
        }
    }

    /// The irradiance atlas, [`DiffuseProbes::irradiance_extent`] texels (for the image
    /// hashes, #207).
    pub fn irradiance(&self) -> ImageHandle {
        self.irradiance
    }

    /// The distance atlas, [`DiffuseProbes::distance_extent`] texels (for the image hashes).
    pub fn distance(&self) -> ImageHandle {
        self.distance
    }
}

/// The world cell of a cascade's first probe: the camera rounded to the cascade's cells, less
/// half the counts, so the probes always reach (counts / 2 − 1) cells from the camera
/// whichever way it sits in its cell (`cascade_weight` in `probes.slang` relies on it).
fn cascade_origin(camera: Vec3, spacing: f32, counts: [u32; 3]) -> IVec3 {
    let cell = (camera / spacing).round();
    IVec3::new(cell.x as i32, cell.y as i32, cell.z as i32)
        - IVec3::new(counts[0] as i32, counts[1] as i32, counts[2] as i32) / 2
}

/// A uniformly random rotation from `index` alone (reproducible captures): three
/// numbers from a hash of the index, turned into a unit quaternion (Shoemake, "Uniform Random
/// Rotations", Graphics Gems III, 1992).
fn frame_rotation(index: u64) -> Mat3 {
    let mut state = index.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    let mut next = || {
        // splitmix64
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    };
    let (u1, u2, u3) = (next(), next(), next());
    let tau = std::f32::consts::TAU;
    let (a, b) = ((1.0 - u1).sqrt(), u1.sqrt());
    Mat3::from_quat(
        Quat::from_xyzw(
            a * (tau * u2).sin(),
            a * (tau * u2).cos(),
            b * (tau * u3).sin(),
            b * (tau * u3).cos(),
        )
        .normalize(),
    )
}

/// The probes: their maps, their rays and state, and the passes that update them.
pub struct Probes {
    params: ProbeParams,
    trace: Pipeline,
    state: Pipeline,
    blend: Pipeline,
    /// The settled probes woken where the movers pass (#79, #69).
    wake: Pipeline,
    /// The settled probes woken about a region set added or removed (#338), and per frame slot
    /// the boxes they stand in.
    wake_regions: Pipeline,
    /// The far rooms' daylight (#356), with [`ProbeParams::far_room_daylight`] and regions.
    far_pass: Pipeline,
    far: Option<FarBuffers>,
    /// Towards the sun, and its light per unit of its illuminance ([`Self::set_sun`]).
    sun: [Vec3; 2],
    /// The sun's illuminance, lux ([`Self::set_sun`]): the resolve's units.
    sun_illuminance: f32,
    /// The finest cascade's centre from the camera, metres ([`Self::set_focus`]).
    focus: Vec3,
    /// Each room's lamps that are on, lumens per channel ([`Self::set_room_lamps`], #363).
    room_lumens: std::collections::BTreeMap<u32, [f32; 3]>,
    wake_boxes: Vec<Buffer>,
    irradiance: GraphImage,
    distance: GraphImage,
    rays: GraphBuffer,
    data: GraphBuffer,
    /// D-097's first step (#388, `FORGE_GI_BAKED=1`): each ray's hit as first traced, relit every
    /// frame without a ray; its rays' directions then never turn.
    baked: Option<GraphBuffer>,
    /// The probe debug view ([`Self::set_debug`]): each probe's last update's record, made when
    /// the view is first asked for, and the view's mode (0 off).
    debug: Option<GraphBuffer>,
    debug_mode: u32,
    /// Each probe's region (D-068), `REGION_NONE` until its first update with regions.
    region: GraphBuffer,
    /// The scene's region volumes in sets and the grids that find them, when it knows its rooms
    /// (D-068; added and removed as it runs, #338).
    regions: Option<RegionStore>,
    /// The set [`Self::set_regions`] made, which [`Self::set_doorway`] edits.
    whole: Option<RegionSetId>,
    /// Zeros, what the field's region pointers name in a scene without regions: one empty cell, a
    /// volume and an index, so the region lookup's reads stay in a buffer where the GPU reads
    /// ahead of its early return (`region_at` in `probes.slang`).
    no_regions: Buffer,
    fields: Vec<Buffer>,
    /// The rooms' own probe grids (D-078), with [`ProbeParams::rooms`].
    rooms: Option<RoomGrids>,
    /// Per cascade, the origin of the last update.
    origins: [IVec3; MAX_CASCADES],
    /// Every probe starts over at the next update.
    reset: bool,
}

impl Probes {
    /// Compiles the passes (`gi/probe rays` needs ray queries) and creates the atlases, the
    /// rays' buffer and the probes' state, every probe inactive until its first update.
    pub fn new(
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        params: ProbeParams,
    ) -> Result<Self> {
        assert!(
            params.cascades >= 1 && params.cascades as usize <= MAX_CASCADES,
            "1 to {MAX_CASCADES} cascades"
        );
        assert!(
            params
                .counts
                .iter()
                .chain(params.finest_counts.iter().flatten())
                .all(|&n| n >= 4 && n % 2 == 0),
            "even counts of at least 4"
        );
        assert!(
            (FIXED_RAYS + 32..=MAX_RAYS).contains(&params.rays),
            "64 to 256 rays"
        );
        assert!(params.cadence >= 1, "a cadence of at least 1");
        let compute = |file: &str, entry: &str, push: usize, name: &str| -> Result<Pipeline> {
            let module = device
                .create_shader_module(&shaders.compile(file, entry, ShaderStage::Compute)?, name)?;
            let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                shader: (module, entry),
                push_constant_bytes: push as u32,
                name,
            });
            device.destroy_shader_module(module);
            pipeline
        };
        let atlas = |tile: u32, format: vk::Format, name: &str| {
            let [width, height] = params.atlas_size(tile);
            GraphImage::new(
                device,
                ImageDesc {
                    width,
                    height,
                    format,
                    usage: vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
                    aspect: vk::ImageAspectFlags::COLOR,
                    mip_levels: 1,
                    name,
                },
            )
        };
        let probes = u64::from(params.probe_count());
        let rays = GraphBuffer::new(device.create_buffer(BufferDesc {
            size: probes * u64::from(params.rays) * 8,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
            location: MemoryLocation::GpuOnly,
            category: MemoryCategory::Work,
            name: "probe rays",
        })?);
        // D-097's first step (#388): the rays' hits kept and relit (a prototype behind a variable,
        // to measure against Forge's path before the cells' baked format).
        let baked = if std::env::var("FORGE_GI_BAKED").is_ok_and(|v| v == "1") {
            let size = probes * u64::from(params.rays) * BAKED_HIT_BYTES;
            let buffer = device.create_buffer(BufferDesc {
                size,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
                location: MemoryLocation::GpuOnly,
                category: MemoryCategory::Work,
                name: "probe baked hits",
            })?;
            // Keys of zero: no hit kept yet (a probe's key is never zero).
            device.execute_compute_once_on(QueueKind::Compute, |commands| {
                commands.fill_buffer(&buffer, 0, size, 0);
            })?;
            tracing::info!(
                mib = size >> 20,
                "the probes' rays baked and relit (D-097, #388)"
            );
            Some(GraphBuffer::new(buffer))
        } else {
            None
        };
        let data = device.create_buffer(BufferDesc {
            size: probes * 16,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::TRANSFER_SRC,
            location: MemoryLocation::GpuOnly,
            category: MemoryCategory::Work,
            name: "probe state",
        })?;
        let inactive = vec![[0.0, 0.0, 0.0, PROBE_INACTIVE]; probes as usize];
        device.write_buffer_staged(&data, 0, bytemuck::cast_slice(&inactive))?;
        let region = device.create_buffer(BufferDesc {
            size: probes * 4,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            location: MemoryLocation::GpuOnly,
            category: MemoryCategory::Work,
            name: "probe regions",
        })?;
        device.write_buffer_staged(
            &region,
            0,
            bytemuck::cast_slice(&vec![REGION_NONE; probes as usize]),
        )?;
        let no_regions = device.create_buffer(BufferDesc {
            size: 256,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            location: MemoryLocation::GpuOnly,
            category: MemoryCategory::Work,
            name: "no probe regions",
        })?;
        device.write_buffer_staged(&no_regions, 0, &[0_u8; 256])?;
        let wake_boxes = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                device.create_buffer(BufferDesc {
                    size: (MAX_WAKE_BOXES * 32) as u64,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("probe wake boxes {i}"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let fields = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                device.create_buffer(BufferDesc {
                    size: std::mem::size_of::<GpuProbeField>() as u64,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER,
                    location: MemoryLocation::CpuToGpu,
                    category: MemoryCategory::Frame,
                    name: &format!("probe field {i}"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            params,
            trace: compute(
                "meshlet.slang",
                "probe_trace_main",
                std::mem::size_of::<TracePush>(),
                "probe rays",
            )?,
            state: compute(
                "probe_update.slang",
                "probe_state_main",
                std::mem::size_of::<UpdatePush>(),
                "probe state",
            )?,
            blend: compute(
                "probe_update.slang",
                "probe_blend_main",
                std::mem::size_of::<UpdatePush>(),
                "probe blend",
            )?,
            wake: compute(
                "probe_update.slang",
                "probe_wake_main",
                std::mem::size_of::<WakePush>(),
                "probe wake",
            )?,
            wake_regions: compute(
                "probe_update.slang",
                "probe_wake_regions_main",
                std::mem::size_of::<WakeRegionsPush>(),
                "probe wake regions",
            )?,
            far_pass: compute(
                "probe_update.slang",
                "far_rooms_main",
                std::mem::size_of::<FarPush>(),
                "far rooms",
            )?,
            far: None,
            sun: [Vec3::Y, Vec3::ZERO],
            sun_illuminance: 1.0,
            focus: Vec3::ZERO,
            room_lumens: Default::default(),
            wake_boxes,
            irradiance: atlas(
                IRRADIANCE_TILE,
                vk::Format::R16G16B16A16_SFLOAT,
                "probe irradiance",
            )?,
            distance: atlas(DISTANCE_TILE, vk::Format::R16G16_SFLOAT, "probe distance")?,
            rays,
            baked,
            debug: None,
            debug_mode: 0,
            data: GraphBuffer::new(data),
            region: GraphBuffer::new(region),
            regions: None,
            whole: None,
            no_regions,
            fields,
            rooms: params
                .rooms
                .map(|r| {
                    let pool = RoomGridParams {
                        probes: params.probe_count() - params.cascade_probes(),
                        ..r
                    };
                    RoomGrids::new(device, pool, params.cascade_probes())
                })
                .transpose()?,
            origins: [IVec3::ZERO; MAX_CASCADES],
            reset: true,
        })
    }

    /// The scene's rooms (D-068, `research/probe-leaks-indoors.md`): a probe then lights only
    /// the surfaces of its own region, across a doorway both sides' in proportion, and outside
    /// every volume the outside's. None: every probe lights every surface, as before. Every
    /// probe starts over at the next update.
    pub fn set_regions(&mut self, device: &Arc<Device>, volumes: &[RegionVolume]) -> Result<()> {
        self.reset = true;
        self.whole = None;
        if let Some(rooms) = self.rooms.as_mut() {
            rooms.clear();
        }
        if volumes.is_empty() {
            self.regions = None;
            self.far = None;
            return Ok(());
        }
        let capacity = RegionStore::fitting(volumes);
        let mut store = RegionStore::new(device, capacity)?;
        self.whole = Some(store.add(device, volumes, false)?);
        self.regions = Some(store);
        self.far = self
            .params
            .far_room_daylight
            .map(|_| FarBuffers::new(device, capacity.volumes))
            .transpose()?;
        Ok(())
    }

    /// Whether the probes know any of the scene's rooms now ([`Self::set_regions`] gave volumes,
    /// or sets [`Self::add_regions`] added are live): the light lists and D-090's `auto` ask them
    /// where a point is; without, everything is outside. A store [`Self::reserve_regions`] made
    /// and nothing added to yet, or whose sets were all removed, holds none.
    pub fn has_regions(&self) -> bool {
        self.regions.as_ref().is_some_and(|r| r.live_volumes() > 0)
    }

    /// Shuts or opens doorway `volume` (its place in what [`Self::set_regions`] was given, #327):
    /// `Some(s)`, its door's leaf at `s` (0 to 1) of the way across from its `region` side, each
    /// side of it lit by its own probes alone; `None`, open, the doorway ramping from one side to
    /// the other. From the next frame, without starting the probes over: those round the door
    /// settle as their light changes. Any other volume is left as it is.
    pub fn set_doorway(
        &mut self,
        _device: &Arc<Device>,
        volume: usize,
        shut: Option<f32>,
    ) -> Result<()> {
        if let Some(id) = self.whole {
            self.set_doorway_of(id, volume, shut);
        }
        Ok(())
    }

    /// Makes room for region sets a scene adds and removes as it runs (#338: a streamed cell's
    /// rooms, [`Self::add_regions`]): the regions so far are dropped, and every probe starts over
    /// at the next update.
    pub fn reserve_regions(
        &mut self,
        device: &Arc<Device>,
        capacity: RegionCapacity,
    ) -> Result<()> {
        self.reset = true;
        self.whole = None;
        if let Some(rooms) = self.rooms.as_mut() {
            rooms.clear();
        }
        self.regions = Some(RegionStore::new(device, capacity)?);
        self.far = self
            .params
            .far_room_daylight
            .map(|_| FarBuffers::new(device, capacity.volumes))
            .transpose()?;
        Ok(())
    }

    /// The sun the far rooms' daylight takes (#356): `direction` towards it, `color` its light
    /// per unit of its illuminance, as the sky's light is given, and `illuminance` that, lux (the
    /// resolve's unit, which the far rooms' lamps are given in, #363). Kept until set again.
    pub fn set_sun(&mut self, direction: Vec3, color: Vec3, illuminance: f32) {
        self.sun = [direction.normalize_or_zero(), color];
        self.sun_illuminance = illuminance;
    }

    /// Stands the finest cascade `offset` metres from the camera, where the view looks rather than
    /// round the camera (D-088's coverage measure, `r.gi.probe_ahead`); the coarser cascades stay
    /// round the camera. It scrolls by whole cells as the camera's does. Zero, as by default: round
    /// the camera. Kept until set again.
    pub fn set_focus(&mut self, offset: Vec3) {
        self.focus = offset;
    }

    /// The probe debug view (`r.show.probes`, `probe_debug_tint` in `probes.slang`): at each
    /// surface, what the probes its lookup reads did at their last update. `mode` 1 their state
    /// (red young or reset, green settled, blue a settled one whose update lowered what it keeps),
    /// 2 how much their update changed their irradiance, 3 their distances (a heat scale, black
    /// 0.01 % to red 10 %); 0 off. Each probe's record (16 bytes) is made at the first ask and
    /// kept. Kept until set again.
    pub fn set_debug(&mut self, device: &Arc<Device>, mode: u32) -> Result<()> {
        if mode != 0 && self.debug.is_none() {
            let size = u64::from(self.params.probe_count()) * 16;
            let buffer = device.create_buffer(BufferDesc {
                size,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
                location: MemoryLocation::GpuOnly,
                category: MemoryCategory::Work,
                name: "probe debug records",
            })?;
            device.execute_compute_once_on(QueueKind::Compute, |commands| {
                commands.fill_buffer(&buffer, 0, size, 0);
            })?;
            self.debug = Some(GraphBuffer::new(buffer));
        }
        self.debug_mode = mode;
        Ok(())
    }

    /// The scene's lamps this frame and the shares of them it lights (#363,
    /// [`ProbeParams::far_room_lamps`], [`crate::lamps::choose_shares`]): each room's that are on,
    /// summed for the far rooms' light round their walls; the far rooms' records are written again
    /// when they change.
    pub fn set_room_lamps(&mut self, lamps: &[crate::lamps::Lamp], kept: &[(usize, f32)]) {
        let Some(factors) = self.params.far_room_lamps else {
            return;
        };
        let lumens = crate::lamps::room_lumens(lamps, kept, factors);
        if lumens != self.room_lumens {
            self.room_lumens = lumens;
            if let Some(far) = self.far.as_mut() {
                far.set_lamps(&self.room_lumens);
            }
        }
    }

    /// Adds `volumes` as a set (#338: a cell's rooms, its regions' ids its own, global to the
    /// scene, and its volumes not overlapping another set's), from the next frame: the probes
    /// about it are woken and take their region anew, the others keep theirs. Fails without room
    /// ([`Self::reserve_regions`]).
    pub fn add_regions(
        &mut self,
        device: &Arc<Device>,
        volumes: &[RegionVolume],
    ) -> Result<RegionSetId> {
        let store = self.regions.as_mut().ok_or_else(|| {
            forge_gpu::GpuError::Unsupported(
                "region sets need room first (`Probes::reserve_regions`)".into(),
            )
        })?;
        if let Some(far) = self.far.as_mut() {
            far.invalidate();
        }
        store.add(device, volumes, true)
    }

    /// Removes set `id` (#338) from the next frame: the probes about it are woken. Nothing for a
    /// set not in.
    pub fn remove_regions(&mut self, id: RegionSetId) -> Result<()> {
        if let Some(far) = self.far.as_mut() {
            far.invalidate();
        }
        match self.regions.as_mut() {
            Some(store) => store.remove(id),
            None => Ok(()),
        }
    }

    /// Shuts or opens doorway `volume` of set `id` (its place in what [`Self::add_regions`] was
    /// given), as [`Self::set_doorway`] does.
    pub fn set_doorway_of(&mut self, id: RegionSetId, volume: usize, shut: Option<f32>) {
        if let Some(store) = self.regions.as_mut() {
            store.set_doorway(id, volume, shut.map_or(0.0, |s| s.clamp(1e-3, 1.0)));
        }
    }

    /// The room grids live (D-078), for logs and tests: each one's region, probes and share of
    /// its room's light.
    pub fn room_grids(&self) -> Vec<(u32, u32, f32)> {
        self.rooms.as_ref().map_or_else(Vec::new, RoomGrids::live)
    }

    /// The layout and update this was made with.
    pub fn params(&self) -> &ProbeParams {
        &self.params
    }

    /// The irradiance atlas's size, texels ([`ProbeLight::irradiance`]).
    pub fn irradiance_extent(&self) -> [u32; 2] {
        self.params.atlas_size(IRRADIANCE_TILE)
    }

    /// The distance atlas's size, texels ([`ProbeLight::distance`]).
    pub fn distance_extent(&self) -> [u32; 2] {
        self.params.atlas_size(DISTANCE_TILE)
    }

    /// Bytes of the atlases, the rays and the probes' state (and the debug view's records, once
    /// asked for).
    pub fn bytes(&self) -> u64 {
        let texels = |tile: u32| {
            let [w, h] = self.params.atlas_size(tile);
            u64::from(w) * u64::from(h)
        };
        texels(IRRADIANCE_TILE) * 8
            + texels(DISTANCE_TILE) * 4
            + self.rays.size()
            + self.data.size()
            + self.region.size()
            + self.no_regions.size()
            + self.regions.as_ref().map_or(0, RegionStore::bytes)
            + self.wake_boxes.iter().map(Buffer::size).sum::<u64>()
            + self.rooms.as_ref().map_or(0, RoomGrids::bytes)
            + self.debug.as_ref().map_or(0, |b| b.size())
    }

    /// Every probe's offset from its cell's centre (xyz, metres) and state and age (w: the
    /// state, 0 active, 1 inactive, 2 active and starting over, plus 4 × the updates it has
    /// had, up to 8, then 9 once settled, `probe_state` in `probes.slang`) as the last
    /// submitted frame left them, in probe
    /// order (`probe_index` in `probes.slang`). Waits for the device: for logs and tests.
    pub fn read_states(&self, device: &Arc<Device>) -> Result<Vec<[f32; 4]>> {
        let bytes =
            device.read_back(&self.data, 0, u64::from(self.params.cascade_probes()) * 16)?;
        Ok(bytemuck::cast_slice(&bytes).to_vec())
    }

    /// Starts every probe over at the next update (after the probes were off for a while, or
    /// the camera jumped).
    pub fn reset(&mut self) {
        self.reset = true;
    }

    /// Declares this frame's three passes around the camera at `camera` (metres in the scene
    /// frame, `camera.relative_to(scene.origin())`: the frame the rays trace in, issue #93), with
    /// the scene of the renderer's frame block at `frame` (its TLAS, instances and materials,
    /// [`crate::MeshletRenderer::frame_address`]) and the sky's light and table, and returns
    /// what the resolve reads.
    ///
    /// `noise_frame` picks the rays' rotation and the settled probes' turn. The city passes
    /// TAA's frame modulo its jitter's period times the cadence, as for the ambient occlusion
    /// (issue #48): the rotations then repeat with the jitter, the maps of a still scene settle
    /// into the same cycle and TAA averages it, where a new rotation every frame kept them
    /// wandering (measured: the static view's slow change 0.27 % of pixels, 0.09 % without
    /// probes). A rotation lasts one round of turns (`cadence` frames), so every probe meets
    /// each of the cycle's rotations.
    ///
    /// `movers` are the frame's movers ([`crate::DrawTargets::movers`], #79): the rays meet
    /// them in their own acceleration structure. `clouds` is the clouds' shadow on the sun's
    /// light ([`crate::Clouds::shadow`]): what a ray meets is lit by the sun under it, as the
    /// pixels are (#422).
    #[allow(clippy::too_many_arguments)]
    pub fn update<'f>(
        &'f mut self,
        graph: &mut FrameGraph<'f>,
        slot: FrameSlot,
        frame: u64,
        sky: SkyLight,
        camera: Vec3,
        noise_frame: u64,
        movers: Option<MoversFrame>,
        clouds: Option<crate::CloudShadow>,
    ) -> ProbeLight {
        let p = self.params;
        let mut cascades = [GpuCascade::zeroed(); MAX_CASCADES];
        for (c, cascade) in cascades.iter_mut().enumerate().take(p.cascades as usize) {
            let spacing = p.spacing * (1u32 << c) as f32;
            let counts = p.cascade_counts(c as u32);
            let centre = if c == 0 { camera + self.focus } else { camera };
            let origin = cascade_origin(centre, spacing, counts);
            // After a reset, a previous origin two volumes away: every probe is new.
            let previous = if self.reset {
                origin + 2 * IVec3::new(counts[0] as i32, counts[1] as i32, counts[2] as i32)
            } else {
                self.origins[c]
            };
            self.origins[c] = origin;
            *cascade = GpuCascade {
                origin: origin.to_array(),
                spacing,
                previous: previous.to_array(),
                pad: 0,
                counts,
                first_row: p.first_row(c as u32),
            };
        }
        // The first update after a reset lights its rays' hits by the sun alone (#171).
        let first_update = std::mem::take(&mut self.reset);
        // One rotation per round of turns: each probe meets every rotation of the cycle.
        // Baked (#388): the rays never turn, so each meets the hit it keeps.
        let rotation = if self.baked.is_some() {
            Mat3::IDENTITY
        } else {
            frame_rotation(noise_frame / u64::from(p.cadence))
        };
        let row = |r: usize| {
            let v = rotation.row(r);
            [v.x, v.y, v.z, 0.0]
        };
        let texel = |tile: u32| {
            let [w, h] = p.atlas_size(tile);
            [1.0 / w as f32, 1.0 / h as f32]
        };
        let empty = self.no_regions.address();
        // The regions this frame reads (#338): this slot's copies of the sets' table, the coarse
        // grid and the doorways' splits brought up to the edits; zeros without regions.
        let regions = self.regions.as_mut().map(|r| r.frame(slot.index));
        let wake_boxes = self
            .regions
            .as_mut()
            .map(RegionStore::take_wake)
            .unwrap_or_default();
        // The rooms' grids this frame reads (D-078), started over with the cascades.
        let rooms = match (self.rooms.as_mut(), self.regions.as_ref()) {
            (Some(grids), store) => {
                if first_update {
                    grids.restart();
                }
                Some(match store {
                    Some(store) => grids.frame(slot.index, camera, store.rooms()),
                    None => grids.frame(slot.index, camera, std::iter::empty()),
                })
            }
            (None, _) => None,
        };
        // The far rooms' daylight (#356): their windows, and the table's keys with the fixed
        // share in every entry until the pass writes its room's; flattened when the sets change,
        // and written once into each slot then.
        let far = match (
            p.far_room_daylight,
            self.far.as_mut(),
            self.regions.as_ref(),
        ) {
            (Some(daylight), Some(bufs), Some(store)) => {
                if bufs.flat.is_none() {
                    bufs.flat =
                        Some(bufs.flatten(store.far_rooms(), p.far_room_sky, &self.room_lumens));
                }
                let (rooms, windows, table, _) = bufs.flat.as_ref().expect("flattened above");
                if !bufs.written[slot.index] {
                    bufs.rooms[slot.index].write(0, rooms);
                    bufs.windows[slot.index].write(0, windows);
                    bufs.table[slot.index].write(0, table);
                    bufs.written[slot.index] = true;
                    bufs.lamps_written[slot.index] = true;
                } else if !bufs.lamps_written[slot.index] {
                    bufs.rooms[slot.index].write(0, rooms);
                    bufs.lamps_written[slot.index] = true;
                }
                Some((
                    daylight,
                    rooms.len() as u32,
                    bufs.capacity[2] - 1,
                    bufs.table[slot.index].address(),
                ))
            }
            _ => None,
        };
        let field = GpuProbeField {
            rotation: [row(0), row(1), row(2)],
            cascades,
            atlas_row: p.atlas_row(),
            atlas_pad: [0; 2],
            cascade_count: p.cascades,
            camera: camera.to_array(),
            rays: p.rays,
            ray_data: self.rays.address(),
            probe_data: self.data.address(),
            irradiance_image: self.irradiance.sampled().0,
            distance_image: self.distance.sampled().0,
            irradiance_storage: self.irradiance.storage(0).0,
            distance_storage: self.distance.storage(0).0,
            irradiance_texel: texel(IRRADIANCE_TILE),
            distance_texel: texel(DISTANCE_TILE),
            hysteresis: p.hysteresis,
            settled_hysteresis: p.hysteresis.powi(p.cadence as i32),
            cadence: p.cadence,
            phase: (noise_frame % u64::from(p.cadence)) as u32,
            probe_region: self.region.address(),
            region_volumes: regions.as_ref().map_or(empty, |r| r.volumes),
            region_cells: regions.as_ref().map_or(empty, |r| r.cells),
            region_indices: regions.as_ref().map_or(empty, |r| r.indices),
            region_sets: regions.as_ref().map_or(empty, |r| r.sets),
            region_top: regions.as_ref().map_or(empty, |r| r.top),
            region_top_list: regions.as_ref().map_or(empty, |r| r.top_list),
            region_splits: regions.as_ref().map_or(empty, |r| r.splits),
            region_cell: REGION_CELL,
            region_top_cell: TOP_CELL,
            region_top_mask: regions.as_ref().map_or(0, |r| r.top_mask),
            region_count: regions.as_ref().map_or(0, |r| r.count),
            far_room_sky: p.far_room_sky,
            sample_bias: p.sample_bias,
            region_pad: 0,
            room_slots: rooms.as_ref().map_or(empty, |r| r.slots),
            room_grids: rooms.as_ref().map_or(empty, |r| r.grids),
            room_table: rooms.as_ref().map_or(empty, |r| r.table),
            room_first: p.cascade_probes(),
            room_mask: rooms.as_ref().map_or(0, |r| r.table_mask),
            room_count: rooms.as_ref().map_or(0, |r| r.count),
            room_rays: p
                .rooms
                .and_then(|r| r.rays)
                .map_or(p.rays, |n| n.clamp(FIXED_RAYS + 32, p.rays)),
            far_mask: far.map_or(0, |f| f.2),
            far_lamp_scale: 1.0 / self.sun_illuminance.max(1e-9),
            far_table: far.map_or(0, |f| f.3),
            focus: (camera + self.focus).to_array(),
            debug_mode: if self.debug.is_some() {
                self.debug_mode
            } else {
                0
            },
            baked: self.baked.as_ref().map_or(0, |b| b.address()),
            debug: match (&self.debug, self.debug_mode) {
                (Some(b), 1..) => b.address(),
                _ => 0,
            },
        };
        self.fields[slot.index].write(0, &[field]);

        let this: &'f Self = self;
        let address = this.fields[slot.index].address();
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let rays = graph.import_buffer(&this.rays);
        let baked = this.baked.as_ref().map(|b| graph.import_buffer(b));
        let debug = match (&this.debug, this.debug_mode) {
            (Some(b), 1..) => Some(graph.import_buffer(b)),
            _ => None,
        };
        let data = graph.import_buffer(&this.data);
        let region = graph.import_buffer(&this.region);
        let irradiance = graph.import(&this.irradiance);
        let distance = graph.import(&this.distance);
        // The far rooms' daylight (#356), before anything reads the table: the probes' rays
        // meet far rooms too.
        let far_table = match (far, this.far.as_ref()) {
            (Some((daylight, rooms, _, _)), Some(bufs)) => {
                let table = graph.import_buffer(&bufs.table[slot.index]);
                let far_pass = &this.far_pass;
                let [sun, color] = this.sun;
                let push = FarPush {
                    field: address,
                    rooms: bufs.rooms[slot.index].address(),
                    windows: bufs.windows[slot.index].address(),
                    sky: sky.address,
                    sun: sun.to_array(),
                    sun_luma: color.dot(Vec3::new(0.2126, 0.7152, 0.0722)),
                    daylight,
                    count: rooms,
                    lamps: if p.far_room_lamps.is_some() { 1.0 } else { 0.0 },
                    pad: 0,
                };
                if rooms > 0 {
                    graph
                        .pass("gi/far rooms")
                        .queue(QueueKind::Compute)
                        .buffer(sky.buffer, BufferAccess::ShaderRead(compute))
                        .buffer(table, BufferAccess::ShaderReadWrite(compute))
                        .run(move |_, commands| {
                            commands.bind_pipeline(far_pass);
                            commands.push_constants(far_pass, &push);
                            commands.dispatch(rooms.div_ceil(64), 1, 1);
                            Ok(())
                        });
                }
                Some(table)
            }
            _ => None,
        };
        let count = p.probe_count();
        let spread = [count.min(MAX_GROUPS), count.div_ceil(MAX_GROUPS)];
        // The settled probes whose cells the movers entered or left settle again (#79, #69),
        // before this frame's rays: as young probes, they take them.
        let movers = movers.filter(|_| p.movers);
        if let Some(m) = movers.filter(|m| m.count > 0) {
            let wake = &this.wake;
            let push = WakePush {
                field: address,
                now: m.records,
                before: m.previous,
                count: m.count,
                cascades: p.cascades,
                origin_cell: m.origin.cell.extend(0).to_array(),
                origin_local: m.origin.local.extend(0.0).to_array(),
            };
            graph
                .pass("gi/probe wake")
                .queue(QueueKind::Compute)
                .buffer(m.instances, BufferAccess::ShaderRead(compute))
                .buffer(data, BufferAccess::ShaderReadWrite(compute))
                .run(move |_, commands| {
                    commands.bind_pipeline(wake);
                    commands.push_constants(wake, &push);
                    commands.dispatch((m.count * p.cascades).div_ceil(64), 1, 1);
                    Ok(())
                });
        }
        // The settled probes about the region sets added or removed since the last frame (#338),
        // young again before this frame's rays: they take their region anew. Past
        // MAX_WAKE_BOXES, the rest as one box round them.
        if !wake_boxes.is_empty() && !first_update {
            let mut boxes: Vec<[f32; 4]> = Vec::with_capacity(2 * MAX_WAKE_BOXES);
            let (head, tail) = wake_boxes.split_at(wake_boxes.len().min(MAX_WAKE_BOXES - 1));
            let mut push_box = |lo: Vec3, hi: Vec3| {
                boxes.push(lo.extend(0.0).to_array());
                boxes.push(hi.extend(0.0).to_array());
            };
            for &(lo, hi) in head {
                push_box(lo, hi);
            }
            if !tail.is_empty() {
                let lo = tail.iter().fold(Vec3::splat(f32::MAX), |a, b| a.min(b.0));
                let hi = tail.iter().fold(Vec3::splat(f32::MIN), |a, b| a.max(b.1));
                push_box(lo, hi);
            }
            let buffer = &this.wake_boxes[slot.index];
            buffer.write(0, &boxes);
            let wake = &this.wake_regions;
            let push = WakeRegionsPush {
                field: address,
                boxes: buffer.address(),
                count: (boxes.len() / 2) as u32,
                probes: count,
            };
            graph
                .pass("gi/probe wake regions")
                .queue(QueueKind::Compute)
                .buffer(data, BufferAccess::ShaderReadWrite(compute))
                .run(move |_, commands| {
                    commands.bind_pipeline(wake);
                    commands.push_constants(wake, &push);
                    commands.dispatch(count.div_ceil(64), 1, 1);
                    Ok(())
                });
        }
        // After a reset the frame updates every probe `RESET_ROUNDS` times (#320): the first round
        // lights its rays' hits by the sun alone, each next one by the sun and the maps the round
        // before left, and every probe is new in each (its maps replaced whole). With one round
        // a room lit only by bounce stood black on the first frame drawn (seen through a window
        // as the scene opened), and the light came on over the next ten.
        let rounds = if first_update { RESET_ROUNDS } else { 1 };
        for round in 0..rounds {
            let trace = &this.trace;
            let first_round = first_update && round == 0;
            graph
                .pass("gi/probe rays")
                .queue(QueueKind::Compute)
                .buffer(sky.buffer, BufferAccess::ShaderRead(compute))
                .image(sky.table, ImageAccess::Sampled(compute))
                .image(irradiance, ImageAccess::Sampled(compute))
                .image(distance, ImageAccess::Sampled(compute))
                .buffer(data, BufferAccess::ShaderRead(compute))
                .buffer(region, BufferAccess::ShaderRead(compute))
                .buffer(rays, BufferAccess::ShaderWrite(compute))
                .with(|b| match baked {
                    Some(h) => b.buffer(h, BufferAccess::ShaderWrite(compute)),
                    None => b,
                })
                .with(|b| match far_table {
                    Some(t) => b.buffer(t, BufferAccess::ShaderRead(compute)),
                    None => b,
                })
                .with(|b| MoversFrame::declare(movers, b, compute, true))
                .with(|b| match clouds {
                    Some(c) => b.image(c.image, ImageAccess::Sampled(compute)),
                    None => b,
                })
                .run(move |resources, commands| {
                    commands.bind_pipeline(trace);
                    commands.push_constants(
                        trace,
                        &TracePush {
                            frame,
                            field: address,
                            sky: sky.address,
                            probe_count: count,
                            first_update: u32::from(first_round),
                            movers: u32::from(movers.is_some()),
                            cloud_shadow: clouds.map_or(u32::MAX, |c| resources.sampled(c.image).0),
                            pad: [0; 2],
                            cloud_frame: clouds.map_or([0.0; 4], |c| c.frame),
                        },
                    );
                    commands.dispatch(p.rays.div_ceil(TRACE_GROUP), spread[0], spread[1]);
                    Ok(())
                });
            let push = UpdatePush {
                field: address,
                probe_count: count,
                pad: 0,
            };
            let state = &this.state;
            graph
                .pass("gi/probe state")
                .queue(QueueKind::Compute)
                .buffer(rays, BufferAccess::ShaderRead(compute))
                .buffer(data, BufferAccess::ShaderReadWrite(compute))
                .buffer(region, BufferAccess::ShaderReadWrite(compute))
                .run(move |_, commands| {
                    commands.bind_pipeline(state);
                    commands.push_constants(state, &push);
                    commands.dispatch(count.div_ceil(64), 1, 1);
                    Ok(())
                });
            let blend = &this.blend;
            graph
                .pass("gi/probe blend")
                .queue(QueueKind::Compute)
                .buffer(rays, BufferAccess::ShaderRead(compute))
                .buffer(data, BufferAccess::ShaderRead(compute))
                .image(irradiance, ImageAccess::StorageReadWrite(compute))
                .image(distance, ImageAccess::StorageReadWrite(compute))
                .with(|b| match debug {
                    Some(d) => b.buffer(d, BufferAccess::ShaderWrite(compute)),
                    None => b,
                })
                .run(move |_, commands| {
                    commands.bind_pipeline(blend);
                    commands.push_constants(blend, &push);
                    commands.dispatch(spread[0], spread[1], 1);
                    Ok(())
                });
        }
        ProbeLight {
            address,
            data,
            region,
            rays,
            irradiance,
            distance,
            far: far_table,
            debug,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::regions::{places, region_grid, split_as_stored, turned};
    use super::*;
    use glam::Vec2;

    /// A box's outline from (x0, z0) to (x1, z1).
    fn outline(x0: f32, z0: f32, x1: f32, z1: f32) -> [Vec2; 4] {
        [
            Vec2::new(x0, z0),
            Vec2::new(x1, z0),
            Vec2::new(x1, z1),
            Vec2::new(x0, z1),
        ]
    }

    /// Two rooms 4 m wide, a partition between them at x = 4 with a doorway, a window's reveal
    /// in the first room's outer wall at z = 0, and the house's body round them, given first.
    fn little_house() -> Vec<RegionVolume> {
        let room = |region, x0, x1| RegionVolume {
            corners: outline(x0, 0.0, x1, 4.0),
            floor: 0.0,
            ceiling: 3.0,
            region,
            other: region,
            kind: RegionKind::Room,
        };
        vec![
            RegionVolume {
                corners: outline(-0.3, -0.3, 8.3, 4.3),
                floor: -0.5,
                ceiling: 3.3,
                region: 0,
                other: 0,
                kind: RegionKind::Solid,
            },
            room(1, 0.0, 3.9),
            room(2, 4.1, 8.0),
            // Corners 0–1 on room 1's side, 3–2 on room 2's, clockwise: the lookup turns it
            // round and swaps its sides.
            RegionVolume {
                corners: [
                    Vec2::new(3.89, 1.0),
                    Vec2::new(3.89, 2.0),
                    Vec2::new(4.11, 2.0),
                    Vec2::new(4.11, 1.0),
                ],
                floor: 0.0,
                ceiling: 2.1,
                region: 1,
                other: 2,
                kind: RegionKind::Doorway,
            },
            RegionVolume {
                corners: outline(1.0, -0.3, 2.0, 0.01),
                floor: 0.9,
                ceiling: 2.1,
                region: 1,
                other: 1,
                kind: RegionKind::Recess,
            },
            // Before the window, the house's own light (#430), clockwise: the lookup turns it
            // round and keeps its sides.
            RegionVolume {
                corners: [
                    Vec2::new(2.0, -0.3),
                    Vec2::new(5.0, -3.3),
                    Vec2::new(-2.0, -3.3),
                    Vec2::new(1.0, -0.3),
                ],
                floor: -1.0,
                ceiling: 2.6,
                region: 0,
                other: 3,
                kind: RegionKind::Throw,
            },
        ]
    }

    /// A doorway set by its place among the volumes given (#327) is the one the table holds there.
    #[test]
    fn a_volume_given_finds_its_place_in_the_lookup_order() {
        let v = little_house();
        let table = ordered(&v);
        let place = places(&v);
        for (i, given) in v.iter().enumerate() {
            let kind = match given.kind {
                RegionKind::Room => 0,
                RegionKind::Recess => 1,
                RegionKind::Doorway => 2,
                RegionKind::Solid => 3,
                RegionKind::Throw => 4,
            };
            let record = &table[place[i] as usize];
            assert_eq!(record.kind, kind);
            assert_eq!((record.floor, record.ceiling), (given.floor, given.ceiling));
        }
        let mut seen = place.clone();
        seen.sort_unstable();
        assert_eq!(seen, (0..v.len() as u32).collect::<Vec<_>>());
    }

    /// A shut doorway's leaf stays where it was given whichever way round its outline goes: a
    /// doorway given clockwise, turned round by the lookup, had its leaf mirrored, so the door
    /// stood on the far room's side and took its probes (#327).
    #[test]
    fn a_shut_doorway_splits_where_given_either_way_round() {
        let house = little_house();
        let doorway = house
            .iter()
            .position(|v| v.kind == RegionKind::Doorway)
            .unwrap();
        let clockwise = house[doorway];
        let c = clockwise.corners;
        let anticlockwise = RegionVolume {
            corners: [c[1], c[0], c[3], c[2]],
            ..clockwise
        };
        assert!(turned(&clockwise) && !turned(&anticlockwise));
        // The leaf 0.2 of the way across from room 1's side (x from 3.89 to 4.11): at 3.934.
        let leaf = 0.2;
        for v in [clockwise, anticlockwise] {
            let mut volumes = house.clone();
            volumes[doorway] = v;
            let split = split_as_stored(leaf, turned(&v));
            for (x, room) in [(3.9, 1), (3.92, 1), (3.95, 2), (4.1, 2)] {
                let hit = region_at(&volumes, Vec3::new(x, 1.0, 1.5));
                assert_eq!(hit.kind, RegionKind::Doorway);
                // The shader's rule (`region_at` in probes.slang): a shut doorway's point is its
                // `region`'s before the leaf, its `other`'s after.
                let side = if hit.ramp < split {
                    hit.region
                } else {
                    hit.other
                };
                assert_eq!(side, room, "x {x}, turned {}", turned(&v));
            }
        }
        // Open stays open.
        assert_eq!(split_as_stored(0.0, true), 0.0);
    }

    /// D-068's lookup: rooms, a doorway's ramp either way round, a reveal, the body, outside.
    #[test]
    fn region_at_finds_rooms_doorways_reveals_and_the_body() {
        let v = little_house();
        let at = |x, y, z| region_at(&v, Vec3::new(x, y, z));
        assert_eq!(at(2.0, 1.5, 2.0).kind, RegionKind::Room);
        assert_eq!(at(2.0, 1.5, 2.0).region, 1);
        assert_eq!(at(6.0, 1.5, 2.0).region, 2);
        // Across the doorway, room 1's probes give way to room 2's.
        let near = at(3.9, 1.0, 1.5);
        assert_eq!(near.kind, RegionKind::Doorway);
        assert!(near.share(1) > 0.9 && near.share(2) < 0.1, "{near:?}");
        let middle = at(4.0, 1.0, 1.5);
        assert!((middle.share(1) - 0.5).abs() < 0.01, "{middle:?}");
        assert!((middle.share(2) - 0.5).abs() < 0.01, "{middle:?}");
        assert!(at(4.1, 1.0, 1.5).share(2) > 0.9);
        assert_eq!(at(4.0, 1.0, 1.5).share(3), 0.0);
        // Over the doorway's head and beside it, the partition: the body's.
        assert_eq!(at(4.0, 2.5, 1.5).kind, RegionKind::Solid);
        assert_eq!(at(4.0, 1.0, 3.0).kind, RegionKind::Solid);
        // The window's reveal is its room's, before the room's own outline.
        let reveal = at(1.5, 1.5, -0.15);
        assert_eq!((reveal.kind, reveal.region), (RegionKind::Recess, 1));
        assert_eq!(at(1.5, 1.5, 0.005).kind, RegionKind::Recess);
        assert_eq!(at(3.0, 1.5, 0.02).kind, RegionKind::Room);
        // Outside the house and over its roof.
        for p in [Vec3::new(10.0, 1.5, 2.0), Vec3::new(2.0, 3.5, 2.0)] {
            let o = region_at(&v, p);
            assert_eq!((o.kind, o.region), (RegionKind::Room, 0), "{p}");
        }
    }

    /// Before a house's opening (#430): the region lookup passes the throw by, outside; the
    /// lamps' finds the house's region there, and nowhere a room or the body stands.
    #[test]
    fn a_throw_gives_the_street_before_an_opening_its_house() {
        let v = little_house();
        let before = Vec3::new(1.5, 0.2, -1.5);
        let hit = region_at(&v, before);
        assert_eq!((hit.kind, hit.region), (RegionKind::Room, 0), "{hit:?}");
        assert_eq!(region_thrown(&v, before), Some(3));
        // Kept its sides when turned round.
        assert!(turned(v.last().unwrap()));
        let throw = ordered(&v).into_iter().find(|g| g.kind == 4).unwrap();
        assert_eq!((throw.region, throw.other), (0, 3));
        // In its room, in the house's body, beside it, behind the house: none.
        for p in [
            Vec3::new(2.0, 1.5, 2.0),
            Vec3::new(1.5, 1.5, -0.25),
            Vec3::new(7.0, 0.2, -1.5),
            Vec3::new(1.5, 0.2, 6.0),
        ] {
            assert_eq!(region_thrown(&v, p), None, "{p}");
        }
    }

    /// The grid the shader walks finds what the plain lookup finds: each volume listed in every
    /// cell it covers.
    #[test]
    fn region_grid_lists_every_volume_where_it_stands() {
        let v = little_house();
        let gpu = ordered(&v);
        let (origin, dims, cells, indices) = region_grid(&gpu);
        for i in 0..400 {
            let p = Vec3::new(
                -1.0 + 10.0 * ((i % 20) as f32 + 0.37) / 20.0,
                1.2,
                -1.0 + 6.0 * ((i / 20) as f32 + 0.61) / 20.0,
            );
            let c = ((Vec2::new(p.x, p.z) - Vec2::from(origin)) / REGION_CELL).floor();
            let listed: Vec<RegionVolume> =
                if c.x < 0.0 || c.y < 0.0 || c.x >= dims[0] as f32 || c.y >= dims[1] as f32 {
                    Vec::new()
                } else {
                    let [first, count] = cells[(c.y as u32 * dims[0] + c.x as u32) as usize];
                    indices[first as usize..(first + count) as usize]
                        .iter()
                        .map(|&k| {
                            let g = gpu[k as usize];
                            RegionVolume {
                                corners: g.corners.map(Vec2::from),
                                floor: g.floor,
                                ceiling: g.ceiling,
                                region: g.region,
                                other: g.other,
                                kind: [
                                    RegionKind::Room,
                                    RegionKind::Recess,
                                    RegionKind::Doorway,
                                    RegionKind::Solid,
                                    RegionKind::Throw,
                                ][g.kind as usize],
                            }
                        })
                        .collect()
                };
            assert_eq!(region_at(&listed, p), region_at(&v, p), "{p}");
        }
    }

    /// `oct_encode` in `probes.slang`.
    fn oct_encode(d: Vec3) -> [f32; 2] {
        let l1 = d.x.abs() + d.y.abs() + d.z.abs();
        let (x, z) = (d.x / l1, d.z / l1);
        let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
        if d.y >= 0.0 {
            [x, z]
        } else {
            [(1.0 - z.abs()) * sign(x), (1.0 - x.abs()) * sign(z)]
        }
    }

    /// `oct_decode` in `probes.slang`.
    fn oct_decode(p: [f32; 2]) -> Vec3 {
        let h = 1.0 - p[0].abs() - p[1].abs();
        let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
        let q = if h >= 0.0 {
            p
        } else {
            [
                (1.0 - p[1].abs()) * sign(p[0]),
                (1.0 - p[0].abs()) * sign(p[1]),
            ]
        };
        Vec3::new(q[0], h, q[1]).normalize()
    }

    /// `border_source` in `probes.slang`.
    fn border_source(t: [u32; 2], texels: u32) -> [u32; 2] {
        let last = texels + 1;
        let (left, right, top, bottom) = (t[0] == 0, t[0] == last, t[1] == 0, t[1] == last);
        let c = if (left || right) && (top || bottom) {
            [if left { texels } else { 1 }, if top { texels } else { 1 }]
        } else if top || bottom {
            [last - t[0], if top { 1 } else { texels }]
        } else if left || right {
            [if left { 1 } else { texels }, last - t[1]]
        } else {
            t
        };
        [c[0] - 1, c[1] - 1]
    }

    #[test]
    fn the_octahedral_map_round_trips() {
        for i in 0..200 {
            let d = Vec3::new(
                (i as f32 * 0.37).sin(),
                (i as f32 * 0.91).cos(),
                (i as f32 * 1.73).sin(),
            )
            .normalize();
            let back = oct_decode(oct_encode(d));
            assert!((back - d).length() < 1e-5, "{d} → {back}");
        }
        assert!((oct_decode([0.0, 0.0]) - Vec3::Y).length() < 1e-6);
        assert!((oct_decode([1.0, 1.0]) + Vec3::Y).length() < 1e-6);
    }

    /// A border texel holds the interior texel nearest to where the map continues across its
    /// edge: across an edge the octahedron folds, (u, v) beyond u = 1 being (2 − u, −v).
    #[test]
    fn a_border_texel_holds_the_direction_just_across_its_edge() {
        for texels in [6u32, 14] {
            let tile = texels + 2;
            let to_p = |t: f32| (t - 1.0) / texels as f32 * 2.0 - 1.0; // tile coordinate → [-1, 1]
            let wrap = |v: f32, w: f32| -> [f32; 2] {
                // Fold a coordinate beyond ±1 back: the other coordinate changes sign.
                if v > 1.0 {
                    [2.0 - v, -w]
                } else if v < -1.0 {
                    [-2.0 - v, -w]
                } else {
                    [v, w]
                }
            };
            for y in 0..tile {
                for x in 0..tile {
                    let src = border_source([x, y], texels);
                    let (px, py) = (to_p(x as f32 + 0.5), to_p(y as f32 + 0.5));
                    let [px, py] = wrap(px, py);
                    let [py, px] = wrap(py, px);
                    let want = oct_decode([px, py]);
                    let got = oct_decode([
                        (src[0] as f32 + 0.5) / texels as f32 * 2.0 - 1.0,
                        (src[1] as f32 + 0.5) / texels as f32 * 2.0 - 1.0,
                    ]);
                    assert!(
                        (want - got).length() < 1e-4,
                        "tile {tile}: ({x}, {y}) holds {src:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_cascade_reaches_past_the_fade_whatever_the_camera() {
        let counts = [24, 12, 24];
        for i in 0..1000 {
            let camera = Vec3::new(
                i as f32 * 1.37 - 700.0,
                i as f32 * 0.29 - 60.0,
                i as f32 * -2.11,
            );
            for spacing in [4.0, 8.0, 64.0] {
                let origin = cascade_origin(camera, spacing, counts);
                for a in 0..3 {
                    let n = counts[a] as f32;
                    let first = (origin[a] as f32 + 0.5) * spacing;
                    let last = (origin[a] as f32 + n - 0.5) * spacing;
                    let reach = (n * 0.5 - 1.0) * spacing;
                    assert!(first <= camera[a] - reach + 1e-3 && last >= camera[a] + reach - 1e-3);
                }
            }
        }
    }

    #[test]
    fn the_frame_rotation_is_a_rotation_and_changes() {
        let a = frame_rotation(0);
        let b = frame_rotation(1);
        assert!((a.determinant() - 1.0).abs() < 1e-5);
        assert!((a * a.transpose() - Mat3::IDENTITY).abs_diff_eq(Mat3::ZERO, 1e-5));
        assert!(!a.abs_diff_eq(b, 1e-3));
        assert!(a.abs_diff_eq(frame_rotation(0), 0.0));
    }

    /// A GPU test (`FORGE_GPU_TESTS=1`): the far rooms' daylight (#356) has its buffers however
    /// the scene gives its rooms, whole (`set_regions`, the village's) or by sets
    /// (`reserve_regions`, a streamed scene's); the first once left it without, and the far rooms
    /// kept the fixed share.
    #[test]
    fn the_far_rooms_daylight_follows_rooms_given_either_way() {
        let Some(gpu) = forge_gpu::Headless::for_test(forge_gpu::headless::shaders_of(env!(
            "CARGO_MANIFEST_DIR"
        ))) else {
            return;
        };
        let params = ProbeParams {
            far_room_daylight: Some(1.0),
            ..ProbeParams::default()
        };
        let mut probes = Probes::new(&gpu.device, &gpu.shaders, params).unwrap();
        probes.set_regions(&gpu.device, &little_house()).unwrap();
        assert!(probes.far.is_some(), "set_regions");
        probes.set_regions(&gpu.device, &[]).unwrap();
        assert!(probes.far.is_none(), "no rooms");
        probes
            .reserve_regions(&gpu.device, RegionStore::fitting(&little_house()))
            .unwrap();
        assert!(probes.far.is_some(), "reserve_regions");
    }
}
