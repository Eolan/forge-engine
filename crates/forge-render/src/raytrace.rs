//! The scene's acceleration structures for ray-traced sun shadows (issue #45, D-008's first
//! tier).
//!
//! One bottom-level structure per mesh, over a cut of its cluster DAG: the finest cut whose
//! triangles fit a budget (every cluster whose `self_error` is at most the cut's error and
//! whose `parent_error` is above it, which is one watertight surface). A coarse surface
//! stands for the full one, so shadow rays start a little off the surface
//! (`SHADOW_BIAS` in `meshlet.slang`). One top-level structure over every instance, its
//! records written from the scene's instance table by a compute pass
//! (`tlas_instances_main`), since the city places its instances on the GPU.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytemuck::{Pod, Zeroable};
use forge_geom::page::{Layout, paged_uv};
use forge_geom::{GpuMeshlet, PAGE_SIZE};
use forge_gpu::{
    AccelerationStructure, BlasTriangles, Buffer, BufferAccess, BufferDesc, BufferHandle,
    ComputePipelineDesc, Device, DynamicBlas, DynamicTlas, FrameGraph, GraphBuffer, MemoryCategory,
    MemoryLocation, Pipeline, Result, ShaderCompiler, ShaderStage, vk,
};

use crate::cells::CellPos;
use crate::opacity;
use crate::streaming::PageStore;

/// The most triangles a mesh may have to be traced as drawn, every triangle (the owner,
/// 2026-10-30: the rays meet what is drawn). The Bistro's large tree, 45,540 triangles, was cut
/// to [`TRIANGLE_BUDGET`] and its rays started inside the traced trunk, which came out black
/// (#367). Above it the mesh is cut, with a warning: the city's towers (3 to 8 M triangles each)
/// and the island's largest meshes (143 M in all) would take gigabytes traced whole.
pub const FULL_DETAIL_UP_TO: u64 = 250_000;
/// Most triangles of a mesh's bottom-level structure where it has more than
/// [`FULL_DETAIL_UP_TO`] (the terrain may take more, see [`TERRAIN_BUDGET`]).
pub const TRIANGLE_BUDGET: u32 = 40_000;
/// Budget of a mesh whose sphere is wider than a kilometre (terrain).
pub const TERRAIN_BUDGET: u32 = 600_000;
/// How far a terrain's shadow rays start off its drawn surface, in multiples of its cut's
/// error (issue #96): the error is the simplifier's estimate, not a bound. On the island's
/// slopes (8.4 M triangles cut to 600 000, an error of 1 m) rays started at the error still met
/// the cut in places; at twice the error none did. Props and rocks keep the shader's
/// `SHADOW_BIAS`: their creases hold the contact shadows a larger start would skip. The shader
/// adds twice the drawn cluster's own error (its `TERRAIN_SHADOW_START`, #106): far away a
/// coarser level than the cut is drawn, and stood under it.
pub const TERRAIN_SHADOW_START: f32 = 2.0;

/// How far a ground's shadow rays start off its drawn surfaces, object space: twice its cut's
/// error ([`TERRAIN_SHADOW_START`]). A ground `named` as such
/// ([`crate::MeshletSceneBuilder::set_ray_terrain`]) and traced whole, at no error, starts just
/// over 0, so that the shader still adds twice its drawn levels' own error: far away they stand
/// under the surface the rays meet. At 0 its rays started by the lamps' rule, at most 15 cm off,
/// and a village's far woods, drawn a metre or two under their canopy, shadowed themselves in
/// dark dashes (D-113).
pub(crate) fn terrain_shadow_start(error: f32, named: bool) -> f32 {
    let start = TERRAIN_SHADOW_START * error;
    if start == 0.0 && named {
        f32::MIN_POSITIVE
    } else {
        start
    }
}

/// Frames between two full builds of a skinned mesh's structure, refitted in between (#169);
/// 0: refits only. Measured in `--lab creatures` with the creatures fallen in heaps and the
/// camera on them, the refitted trees traced as fast as rebuilt ones (`shadow/trace` 0.123 ms
/// both ways) while rebuilding cost 0.07 ms a frame every 16 frames: refits only, until a body
/// deforms more than these.
const BLAS_REBUILD_EVERY: u64 = 0;

/// [`BLAS_REBUILD_EVERY`], or `FORGE_BLAS_REBUILD` when set (frames; 0 for refits only).
fn rebuild_every() -> u64 {
    std::env::var("FORGE_BLAS_REBUILD")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(BLAS_REBUILD_EVERY)
}

/// A sphere of leaves in a crown's volume (D-114): what the rays meet of a tree's crown in the
/// crowns' world, in place of its leaf cards or an opaque proxy. A ray that crosses it takes it as
/// a hit at random, with the chance 1 − exp(−`extinction` × its chord through the sphere), the
/// chord measured in the plant's own space (so a plant drawn larger keeps its crown's share of
/// light let through, as it keeps its leaves).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrownSphere {
    /// Its centre, in the plant's space.
    pub centre: [f32; 3],
    /// Its radius there, metres.
    pub radius: f32,
    /// What a metre of chord through it takes, as an optical depth: G u, half the leaf area per
    /// cubic metre for leaves at random angles (Monsi and Saeki's Beer-Lambert canopy).
    pub extinction: f32,
    /// The radius of its opaque core, which every ray that crosses it is stopped by (0: none):
    /// a drawn crown's lumps have closed cores under their leaf cards, and its shadow a firm
    /// middle that a ball of leaves alone, soft to its edge, has not.
    pub core: f32,
}

impl CrownSphere {
    /// As the rays' table holds it: eight floats.
    fn record(self) -> [f32; 8] {
        let [x, y, z] = self.centre;
        [x, y, z, self.radius, self.extinction, self.core, 0.0, 0.0]
    }

    /// The box round it, its least corner then its greatest.
    fn bounds(self) -> [f32; 6] {
        let [x, y, z] = self.centre;
        let r = self.radius;
        [x - r, y - r, z - r, x + r, y + r, z + r]
    }
}

/// A mesh's DAG cut: the positions and triangle list of its clusters.
pub(crate) struct Cut {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// Per triangle, its section (issue #41): the row after the instance's first it takes.
    pub sections: Vec<u32>,
    /// Per vertex, its UV, when the mesh has them (D-047; empty otherwise): where a ray meets a
    /// cut-out row, its alpha is read there (#171).
    pub uvs: Vec<[f32; 2]>,
    /// The cut's object-space error.
    pub error: f32,
    /// How far the shadow rays of the mesh's drawn surfaces start off them, object space (see
    /// [`TERRAIN_SHADOW_START`]); 0 for the shader's start by the cut's error (`shadow_bias`,
    /// #326), or its `SHADOW_BIAS` where the mesh has cut-out sections; negative for the start
    /// by the cut even then.
    pub shadow_start: f32,
    /// A skinned mesh's the rays follow (#165): its structure is refitted every frame from the
    /// positions the skin pass writes ([`forge_gpu::DynamicBlas`]). A skinned mesh whose rays
    /// keep it as cooked (`MeshletSceneBuilder::set_skin_rays`) has a static cut.
    pub dynamic: bool,
    /// The sections some instance draws cut out (or as jelly), a bit each ([`Cut::split`],
    /// #307): their triangles come last, in the structure's second geometry, not opaque.
    pub masked: u32,
    /// How many of the first triangles are in no masked section: the structure's opaque
    /// geometry (all of them when nothing is masked).
    pub opaque: u32,
    /// A crown's volume (D-114, [`crate::MeshletSceneBuilder::add_crown_volume`]): its spheres,
    /// and no triangle. Its structure is their boxes.
    pub spheres: Vec<CrownSphere>,
}

impl Cut {
    /// A crown volume's cut: its spheres alone.
    pub fn crown(spheres: &[CrownSphere]) -> Cut {
        Cut {
            positions: Vec::new(),
            indices: Vec::new(),
            sections: Vec::new(),
            uvs: Vec::new(),
            error: 0.0,
            shadow_start: 0.0,
            dynamic: false,
            masked: 0,
            opaque: 0,
            spheres: spheres.to_vec(),
        }
    }

    /// Moves the triangles of the sections in `masked` (a bit each; sections from 32 on are
    /// never split) after the others, keeping each side's order (#307). The structure then
    /// takes the others as an opaque geometry, and only the masked ones' reach a ray's query
    /// loop: one cut-out row made every triangle of its instance a candidate (a tree's wood and
    /// its crown's cores with its leaf cards).
    pub fn split(&mut self, masked: u32) {
        let in_masked = |s: u32| s < 32 && masked & (1 << s) != 0;
        let order: Vec<usize> = (0..self.sections.len())
            .filter(|&t| !in_masked(self.sections[t]))
            .chain((0..self.sections.len()).filter(|&t| in_masked(self.sections[t])))
            .collect();
        self.opaque = order
            .iter()
            .take_while(|&&t| !in_masked(self.sections[t]))
            .count() as u32;
        self.masked = masked;
        self.indices = order
            .iter()
            .flat_map(|&t| self.indices[t * 3..t * 3 + 3].iter().copied())
            .collect();
        self.sections = order.iter().map(|&t| self.sections[t]).collect();
    }
}

/// Triangles of `meshlets` (one mesh's clusters) at full detail, as drawn up close.
pub(crate) fn full_triangles(meshlets: &[GpuMeshlet]) -> u64 {
    cut_triangles(meshlets, 0.0)
}

/// Triangles of the cut of `meshlets` (one mesh's clusters) at error `e`.
fn cut_triangles(meshlets: &[GpuMeshlet], e: f32) -> u64 {
    meshlets
        .iter()
        .filter(|m| m.self_error <= e && e < m.parent_error)
        .map(|m| u64::from(m.triangle_count))
        .sum()
}

/// The error of the finest cut of `meshes` (each one mesh's clusters, cut at the same error)
/// with at most `budget` triangles over all of them.
pub(crate) fn cut_error(meshes: &[&[GpuMeshlet]], budget: u32) -> f32 {
    let mut errors: Vec<f32> = meshes
        .iter()
        .flat_map(|m| m.iter().map(|m| m.self_error))
        .collect();
    errors.push(0.0);
    errors.sort_by(f32::total_cmp);
    errors.dedup();
    let triangles = |e: f32| meshes.iter().map(|m| cut_triangles(m, e)).sum::<u64>();
    // Coarser cuts have fewer triangles: the first error whose cut fits (the roots at worst).
    let fit = errors.partition_point(|&e| triangles(e) > u64::from(budget));
    errors[fit.min(errors.len() - 1)]
}

/// The finest cut of `meshlets` with at most `budget` triangles, read from `store`.
pub(crate) fn mesh_cut(
    meshlets: &[GpuMeshlet],
    store: &PageStore,
    budget: u32,
    uvs: bool,
) -> Result<Cut> {
    mesh_cut_at(meshlets, store, cut_error(&[meshlets], budget), budget, uvs)
}

/// The error of the coarsest cut of `meshlets` (one mesh's clusters) whose clusters' own
/// errors are all at or under `most`: the largest of them, 0 (the finest cut) when none is. A
/// cluster's error is its level's against the level below, the largest down to the finest, not
/// their sum: a cut several levels up may stand a little further than `most` from the mesh as
/// drawn up close, as a cut to a budget always could.
pub(crate) fn error_within(meshlets: &[GpuMeshlet], most: f32) -> f32 {
    meshlets
        .iter()
        .map(|m| m.self_error)
        .filter(|&e| e <= most)
        .fold(0.0, f32::max)
}

/// The vertices and the triangles of the cut of `meshlets` (one mesh's clusters) at `error`.
pub(crate) fn cut_size(meshlets: &[GpuMeshlet], error: f32) -> (u64, u64) {
    meshlets
        .iter()
        .filter(|m| m.self_error <= error && error < m.parent_error)
        .fold((0, 0), |(v, t), m| {
            (
                v + u64::from(m.vertex_count),
                t + u64::from(m.triangle_count),
            )
        })
}

/// The cut of `meshlets` at `error`, read from `store` (`budget` only for the log), with its
/// UVs when `uvs` (the mesh's pages carry them).
pub(crate) fn mesh_cut_at(
    meshlets: &[GpuMeshlet],
    store: &PageStore,
    error: f32,
    budget: u32,
    uvs: bool,
) -> Result<Cut> {
    let clusters: Vec<&GpuMeshlet> = meshlets
        .iter()
        .filter(|m| m.self_error <= error && error < m.parent_error)
        .collect();
    let mut pages: Vec<u32> = clusters.iter().map(|m| m.page).collect();
    pages.sort_unstable();
    pages.dedup();
    let bytes = store.read_pages(pages.iter().copied())?;
    let at: HashMap<u32, usize> = pages
        .iter()
        .enumerate()
        .map(|(i, &p)| (p, i * PAGE_SIZE))
        .collect();
    tracing::debug!(
        triangles = cut_triangles(meshlets, error),
        error,
        budget,
        "mesh cut for ray tracing"
    );
    let mut cut = Cut {
        positions: Vec::new(),
        indices: Vec::new(),
        sections: Vec::new(),
        uvs: Vec::new(),
        error,
        shadow_start: 0.0,
        dynamic: false,
        masked: 0,
        opaque: 0,
        spheres: Vec::new(),
    };
    for m in clusters {
        let base = at[&m.page] + m.payload as usize;
        let payload = &bytes[base..at[&m.page] + PAGE_SIZE];
        let layout = Layout::of(m, payload);
        let first = cut.positions.len() as u32;
        cut.positions
            .extend((0..m.vertex_count as usize).map(|v| layout.vertex(payload, v).position));
        cut.indices.extend(
            payload[layout.triangles..layout.triangles + m.triangle_count as usize * 3]
                .iter()
                .map(|&l| first + u32::from(l)),
        );
        // `triangle_section` in `meshlet.slang`: the first `split` triangles take section a.
        let (a, b, split) = (
            m.section & 0xFF,
            (m.section >> 8) & 0xFF,
            (m.section >> 16) & 0xFF,
        );
        cut.sections
            .extend((0..m.triangle_count).map(|t| if t < split { a } else { b }));
        if uvs {
            cut.uvs
                .extend((0..m.vertex_count as usize).map(|v| paged_uv(payload, layout.uvs, v)));
        }
    }
    cut.opaque = cut.sections.len() as u32;
    Ok(cut)
}

/// The push constants' size of `tlas_instances_main` ([`tlas_push`]).
pub(crate) const TLAS_PUSH_BYTES: u32 = std::mem::size_of::<TlasPush>() as u32;

/// `tlas_instances_main`'s push constants over the `count` first instances of the table at
/// `instances`, their meshes' structures' addresses at `blas`, into the records at `records`,
/// the structure in the frame whose zero is `origin` (#220: a dynamic scene's editor's); the
/// rows the instances draw with read from `tables`' meshes and `materials` (#265).
pub(crate) fn tlas_push(
    instances: u64,
    tables: &RayTables,
    records: u64,
    count: u32,
    origin: CellPos,
) -> TlasPush {
    TlasPush {
        instances,
        blas: tables.blas_addresses.address(),
        records,
        rt_meshes: tables.meshes.address(),
        materials: tables.materials,
        count,
        first: 0,
        origin_cell: origin.cell.extend(0).to_array(),
        origin_local: origin.local.extend(0.0).to_array(),
    }
}

/// Updates in place of the static structure (#323) before it is built anew: an update keeps the
/// tree and only refits its boxes, which grow as instances move.
const STATIC_REBUILD_AFTER: u32 = 240;

/// Mirrors `TlasPush` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct TlasPush {
    instances: u64,
    blas: u64,
    records: u64,
    /// The meshes' records ([`GpuRtMesh`]) and the material table: an instance whose rows are
    /// all opaque is marked so in its record, and the rays skip their query loop for it (#265).
    rt_meshes: u64,
    materials: u64,
    count: u32,
    /// The first instance of the table the records cover: 0, or the movers' (#79).
    first: u32,
    /// The scene frame's origin (issue #93): the structure is built in that frame.
    origin_cell: [i32; 4],
    origin_local: [f32; 4],
}

/// Mirrors `RtMesh` in `meshlet.slang`: where a mesh's cut starts in the hit data.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuRtMesh {
    first_vertex: u32,
    first_triangle: u32,
    cut_error: f32,
    shadow_start: f32,
    /// Its first vertex's UV in the UVs, [`NO_UVS`] without them (#171).
    first_uv: u32,
    /// The rows its instances draw with: its cut's highest section and one (#265).
    rows: u32,
    /// The sections in its structure's second geometry, a bit each ([`Cut::masked`], #307).
    masked_sections: u32,
    /// The triangles of its structure's first geometry ([`Cut::opaque`]): a ray's triangle `p`
    /// in the second is the cut's `opaque_triangles + p`.
    opaque_triangles: u32,
    /// The instance material whose cut-out rows its structure's opacity micromaps follow (#333),
    /// [`NO_OPACITY`] without them: an instance whose rows read otherwise turns them off.
    opacity_material: u32,
    /// 1 when its maps hold no opaque cut-out micro-triangle, so that an instance the probes' rays
    /// see keeps them ([`opacity::CutMaps::probes`]).
    opacity_probes: u32,
}

/// [`GpuRtMesh::opacity_material`] of a mesh without opacity micromaps (`RT_NO_OPACITY`).
const NO_OPACITY: u32 = u32::MAX;

/// The rows a cut's instances draw with: its highest section and one.
fn cut_rows(cut: &Cut) -> u32 {
    cut.sections.iter().max().map_or(1, |&s| s + 1)
}

/// [`GpuRtMesh::first_uv`] of a mesh without UVs (`RT_NO_UVS` in the shader).
const NO_UVS: u32 = u32::MAX;

/// Mirrors `RtScene` in `meshlet.slang`: what a ray's hit reads to shade its triangle (issue
/// #50): every cut's positions (three floats a vertex), indices (local to the mesh), sections
/// (one per triangle), the per-mesh offsets and the UVs of the meshes with them (#171).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuRtScene {
    positions: u64,
    indices: u64,
    sections: u64,
    meshes: u64,
    /// Two floats a vertex, for the meshes with UVs (#171).
    uvs: u64,
    /// Eight floats a sphere of the crowns' volumes (D-114, [`CrownSphere`]).
    crowns: u64,
    /// The crowns' top-level structure ([`SceneRays::build_tlas`]), 0: none.
    crowns_tlas: u64,
}

/// What a dynamic scene's rays reserve room for (#220): its meshes, and their cuts' vertices and
/// triangles over all of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RayCapacity {
    pub meshes: u32,
    pub vertices: u32,
    pub triangles: u32,
}

/// A dynamic scene's ray tables (#220), which a worker writes a new mesh's cut into
/// ([`write_cut`]) where no frame reads: a mesh's vertices at its first vertex in the positions
/// and the UVs alike, its triangles at its first triangle in the indices and the sections, its
/// record and its structure's address at its slot.
#[derive(Clone)]
pub(crate) struct RayTables {
    pub positions: Arc<GraphBuffer>,
    pub indices: Arc<Buffer>,
    pub sections: Arc<Buffer>,
    pub meshes: Arc<Buffer>,
    pub uvs: Arc<Buffer>,
    pub blas_addresses: Arc<Buffer>,
    /// The material table's address ([`SceneRays::set_materials`]).
    pub materials: u64,
}

/// The writes that put `cut`, mesh slot `mesh`'s, into `tables` from vertex `first_vertex` and
/// triangle `first_triangle`, with its structure's address `blas` (#220: a worker adding a mesh
/// to a dynamic scene, into ranges no frame reads): (buffer, byte offset, bytes) for
/// [`Device::write_buffers_staged`]. Its UVs, when it has them, take the same place as its
/// vertices.
pub(crate) fn cut_writes<'a>(
    tables: &'a RayTables,
    mesh: u32,
    cut: &'a Cut,
    first_vertex: u32,
    first_triangle: u32,
    blas: u64,
) -> Vec<(&'a Buffer, u64, Cow<'a, [u8]>)> {
    let record = GpuRtMesh {
        first_vertex,
        first_triangle,
        cut_error: cut.error,
        shadow_start: cut.shadow_start,
        first_uv: if cut.uvs.is_empty() {
            NO_UVS
        } else {
            first_vertex
        },
        rows: cut_rows(cut),
        masked_sections: cut.masked,
        opaque_triangles: cut.opaque,
        opacity_material: NO_OPACITY,
        opacity_probes: 0,
    };
    let (v, t) = (u64::from(first_vertex), u64::from(first_triangle));
    let size = std::mem::size_of::<GpuRtMesh>() as u64;
    vec![
        (
            &*tables.positions,
            v * 12,
            Cow::Borrowed(bytemuck::cast_slice(&cut.positions)),
        ),
        (
            &*tables.indices,
            t * 12,
            Cow::Borrowed(bytemuck::cast_slice(&cut.indices)),
        ),
        (
            &*tables.sections,
            t * 4,
            Cow::Borrowed(bytemuck::cast_slice(&cut.sections)),
        ),
        (
            &*tables.uvs,
            v * 8,
            Cow::Borrowed(bytemuck::cast_slice(&cut.uvs)),
        ),
        (
            &*tables.meshes,
            u64::from(mesh) * size,
            Cow::Owned(bytemuck::bytes_of(&record).to_vec()),
        ),
        (
            &*tables.blas_addresses,
            u64::from(mesh) * 8,
            Cow::Owned(blas.to_ne_bytes().to_vec()),
        ),
    ]
}

/// The cuts' positions, in the frame's graph, where a skin pass rewrites a skinned mesh's: a
/// scene's own, or shared with the worker that writes a dynamic scene's new meshes' (#220) into
/// ranges no frame reads, apart from the skinned meshes' (#338).
enum HitPositions {
    Graph(Box<GraphBuffer>),
    Shared(Arc<GraphBuffer>),
}

impl HitPositions {
    fn buffer(&self) -> &Buffer {
        match self {
            Self::Graph(b) => b,
            Self::Shared(b) => b,
        }
    }
}

/// The scene's structures.
pub struct SceneRays {
    /// The static meshes' structures.
    blases: Vec<AccelerationStructure>,
    /// A dynamic scene's (#220): per mesh slot, its structure and its triangles.
    slots: Vec<Option<(AccelerationStructure, u64)>>,
    /// The skinned meshes', refitted every frame (#165) and rebuilt every `rebuild_every`
    /// frames, one mesh a frame in turn (#169).
    dynamic: Vec<DynamicBlas>,
    rebuild_every: u64,
    /// Frames the skinned structures were updated in (their rebuilds' turn).
    skin_frames: AtomicU64,
    /// The cuts' positions (three floats a vertex): the skin pass rewrites a skinned mesh's.
    hit_positions: HitPositions,
    /// Per mesh, its first vertex in `hit_positions`.
    first_vertices: Vec<u32>,
    /// The rest of the cuts' geometry for shading hits (held for `hit_record`, which points
    /// into it: indices, then sections, the per-mesh offsets and the UVs), and the record
    /// (`GpuRtScene`).
    hit_indices: Arc<Buffer>,
    hit_data: [Arc<Buffer>; 3],
    hit_record: Buffer,
    /// The crowns' volumes' spheres (D-114), eight floats each, held for `hit_record`, which
    /// points at them; a dummy one without any.
    _crowns: Arc<Buffer>,
    /// How many spheres the crowns' volumes hold.
    pub crown_spheres: u64,
    /// Bytes of the hit data.
    pub hit_bytes: u64,
    /// Per mesh, its bottom-level structure's address (read by the instance pass).
    blas_addresses: Arc<Buffer>,
    tlas: Option<AccelerationStructure>,
    /// The crowns' volumes' structure (D-114), with the plants' wood beside them: a structure of
    /// its own, which the far shadow rays alone trace. In the scene's, their 25,000 boxes in a
    /// village's wood cost the probes' rays 0.4 ms, which could meet none of them.
    crowns_tlas: Option<AccelerationStructure>,
    /// In a scene whose static instances change at run time (#323): the static structure, built
    /// once and updated in place over the records the edits rewrite, in place of `tlas`; and the
    /// instance pass that writes its records, and the updates since its last full build.
    static_tlas: Option<(DynamicTlas, Pipeline)>,
    static_updates: std::cell::Cell<u32>,
    /// Triangles over the bottom-level structures.
    pub triangles: u64,
    /// The largest object-space error of the meshes' cuts: how far the traced surfaces may
    /// stand from the drawn ones.
    pub max_cut_error: f32,
    /// Milliseconds the bottom-level builds took (with the cuts' reads).
    pub blas_ms: f64,
    /// Milliseconds the top-level build took (with its instance pass), once built.
    pub tlas_ms: f64,
    /// The movers' structure (#79), rebuilt every frame ([`SceneRays::declare_movers`]), and
    /// the instance pass that writes its records.
    movers: Option<(DynamicTlas, Pipeline)>,
    /// The material table's address, which the instance passes read ([`SceneRays::set_materials`]).
    materials: u64,
}

/// The meshes' bottom-level structures, compacted: made off the frames and kept as long as their
/// meshes, they are most of what a scene's rays hold. `FORGE_NO_BLAS_COMPACTION=1` leaves them
/// as built, for the A/B.
pub(crate) fn build_mesh_blases(
    device: &Arc<Device>,
    meshes: &[BlasTriangles<'_>],
) -> Result<Vec<AccelerationStructure>> {
    if std::env::var("FORGE_NO_BLAS_COMPACTION").is_ok_and(|v| v != "0") {
        device.build_blases(meshes, "mesh BLAS")
    } else {
        device.build_blases_compacted(meshes, "mesh BLAS")
    }
}

impl SceneRays {
    /// The scene's material table, at `address`: the instance passes mark an instance whose
    /// rows are all opaque (no cut-out, no jelly), so the rays skip their query loop for it
    /// (#265). Before the first build.
    pub(crate) fn set_materials(&mut self, address: u64) {
        self.materials = address;
    }

    /// Builds one bottom-level structure per cut: a static one, or for a skinned mesh's cut the
    /// rays follow ([`Cut::dynamic`]) one refitted every frame over the hit positions. With `capacity` (a
    /// dynamic scene, #220) the tables have room for the meshes it will take, each mesh's UVs at
    /// its first vertex, and each static mesh's structure is kept by its slot, to leave with it
    /// (a skinned one stays, #338). `opacity`: the cut-out triangles' opacity micromaps
    /// ([`crate::opacity`], #333).
    pub(crate) fn new(
        device: &Arc<Device>,
        cuts: &[Cut],
        ms: f64,
        capacity: Option<RayCapacity>,
        opacity: Option<&opacity::Baked>,
    ) -> Result<Self> {
        let start = std::time::Instant::now();
        // One micromap for every cut's maps; one map at least, for the cuts whose triangles all
        // take special indices.
        let micromap = match opacity {
            Some(baked) if baked.cuts.iter().any(Option::is_some) => {
                let (triangles, data) = if baked.triangles.is_empty() {
                    (
                        vec![forge_gpu::MicromapTriangle {
                            offset: 0,
                            level: 1,
                        }],
                        vec![0_u8],
                    )
                } else {
                    (baked.triangles.clone(), baked.data.clone())
                };
                Some(device.build_opacity_micromap(&triangles, &data, "opacity micromap")?)
            }
            _ => None,
        };
        let maps = |m: usize| -> Option<&opacity::CutMaps> {
            micromap.as_ref()?;
            opacity?.cuts.get(m)?.as_ref()
        };
        // The crowns' volumes (D-114): a structure of boxes each, in a static scene only (no edit
        // brings one yet).
        let crown_boxes: Vec<Vec<[f32; 6]>> = cuts
            .iter()
            .filter(|c| !c.spheres.is_empty())
            .map(|c| c.spheres.iter().map(|s| s.bounds()).collect())
            .collect();
        if capacity.is_some() && !crown_boxes.is_empty() {
            return Err(forge_gpu::GpuError::Unsupported(
                "crown volumes in a dynamic scene".into(),
            ));
        }
        let crown_sets: Vec<forge_gpu::BlasBoxes<'_>> = crown_boxes
            .iter()
            .map(|boxes| forge_gpu::BlasBoxes { boxes })
            .collect();
        let crown_blases = device.build_box_blases(&crown_sets, "crown volume BLAS")?;
        let statics: Vec<BlasTriangles<'_>> = cuts
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.dynamic && c.spheres.is_empty())
            .map(|(m, c)| BlasTriangles {
                positions: &c.positions,
                indices: &c.indices,
                opaque: c.opaque,
                opacity: maps(m).zip(micromap.as_ref()).map(|(maps, micromap)| {
                    forge_gpu::BlasOpacity {
                        micromap,
                        indices: &maps.indices,
                    }
                }),
            })
            .collect();
        let blases = build_mesh_blases(device, &statics)?;
        if let (Some(baked), Some(micromap)) = (opacity, &micromap) {
            let s = &baked.stats;
            tracing::info!(
                cut_out = s.triangles,
                transparent = s.transparent,
                opaque = s.opaque,
                unknown = s.unknown,
                mapped = s.mapped,
                classified = s.classified,
                maps = s.maps,
                micro = ?s.micro,
                finest = s.level,
                mixed = s.mixed,
                probes = s.probes,
                all_unknown = s.unknown_cuts,
                kib = micromap.size() >> 10,
                bake_ms = format_args!("{:.1}", s.ms),
                "opacity micromaps (#333)"
            );
        }
        // The cuts again, for the shaders: one buffer each, the meshes one after another.
        let mut positions: Vec<f32> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut sections: Vec<u32> = Vec::new();
        let mut uvs: Vec<[f32; 2]> = Vec::new();
        let mut crowns: Vec<[f32; 8]> = Vec::new();
        let mut meshes = Vec::with_capacity(cuts.len());
        for (m, c) in cuts.iter().enumerate() {
            // A crown volume's first vertex is its first sphere in the crowns' table: what its
            // instances' records carry to the rays (`tlas_instances_main`).
            let first_vertex = if c.spheres.is_empty() {
                (positions.len() / 3) as u32
            } else {
                crowns.len() as u32
            };
            crowns.extend(c.spheres.iter().map(|s| s.record()));
            let first_uv = match (c.uvs.is_empty(), capacity) {
                (true, _) => NO_UVS,
                // A dynamic scene's UVs stand where its vertices do: a mesh's range frees both.
                (false, Some(_)) => {
                    uvs.resize(first_vertex as usize, [0.0; 2]);
                    first_vertex
                }
                (false, None) => uvs.len() as u32,
            };
            meshes.push(GpuRtMesh {
                first_vertex,
                first_triangle: sections.len() as u32,
                cut_error: c.error,
                shadow_start: c.shadow_start,
                first_uv,
                rows: cut_rows(c),
                masked_sections: c.masked,
                opaque_triangles: c.opaque,
                opacity_material: maps(m)
                    .filter(|_| !c.dynamic)
                    .map_or(NO_OPACITY, |maps| maps.rows),
                opacity_probes: maps(m).is_some_and(|maps| maps.probes).into(),
            });
            uvs.extend_from_slice(&c.uvs);
            positions.extend(c.positions.iter().flatten());
            indices.extend_from_slice(&c.indices);
            sections.extend_from_slice(&c.sections);
        }
        let (vertex_room, triangle_room, mesh_room) = match capacity {
            Some(c) => {
                let (vertices, triangles) = (positions.len() / 3, sections.len());
                if vertices > c.vertices as usize
                    || triangles > c.triangles as usize
                    || cuts.len() > c.meshes as usize
                {
                    return Err(forge_gpu::GpuError::Unsupported(format!(
                        "the rays' cuts ({} meshes, {vertices} vertices, {triangles} triangles) \
                         exceed the room reserved ({c:?})",
                        cuts.len()
                    )));
                }
                (c.vertices as u64, c.triangles as u64, c.meshes as u64)
            }
            None => (
                (positions.len() / 3) as u64,
                sections.len() as u64,
                cuts.len() as u64,
            ),
        };
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        // The skinned meshes' structures are built over the positions and indices themselves.
        let input =
            storage | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
        // A table holding `bytes` with room for `room` bytes in all.
        let table = |bytes: &[u8], room: u64, usage, name| -> Result<Buffer> {
            let buffer = device.create_buffer(BufferDesc {
                size: room.max(bytes.len() as u64).max(4),
                usage: usage | vk::BufferUsageFlags::TRANSFER_DST,
                location: MemoryLocation::GpuOnly,
                category: MemoryCategory::Geometry,
                name,
            })?;
            device.write_buffer_staged(&buffer, 0, bytes)?;
            Ok(buffer)
        };
        let positions_buffer = table(
            bytemuck::cast_slice(&positions),
            vertex_room * 12,
            input,
            "ray hit positions",
        )?;
        let hit_indices = table(
            bytemuck::cast_slice(&indices),
            triangle_room * 12,
            input,
            "ray hit indices",
        )?;
        let mut dynamic = Vec::new();
        let mut built = blases.into_iter();
        let mut crowns_built = crown_blases.into_iter();
        let mut addresses = Vec::with_capacity(cuts.len());
        let mut kept = Vec::new();
        let mut slots = Vec::new();
        for (c, mesh) in cuts.iter().zip(&meshes) {
            if c.dynamic {
                let blas = device.create_dynamic_blas(
                    positions_buffer.address() + u64::from(mesh.first_vertex) * 12,
                    c.positions.len() as u32,
                    hit_indices.address() + u64::from(mesh.first_triangle) * 12,
                    (c.indices.len() / 3) as u32,
                    "skinned mesh BLAS",
                )?;
                addresses.push(blas.address());
                dynamic.push(blas);
                // A slot of its own all the same, so that a slot is its mesh's (#338): no edit
                // removes a skinned mesh.
                if capacity.is_some() {
                    slots.push(None);
                }
            } else if !c.spheres.is_empty() {
                let blas = crowns_built.next().expect("a structure per crown volume");
                addresses.push(blas.address());
                kept.push(blas);
            } else {
                let blas = built.next().expect("a static structure per static cut");
                addresses.push(blas.address());
                if capacity.is_some() {
                    slots.push(Some((blas, c.indices.len() as u64 / 3)));
                } else {
                    kept.push(blas);
                }
            }
        }
        let blases = kept;
        let blas_addresses = table(
            bytemuck::cast_slice(&addresses),
            mesh_room * 8,
            storage,
            "BLAS addresses",
        )?;
        let hit_data = [
            table(
                bytemuck::cast_slice(&sections),
                triangle_room * 4,
                storage,
                "ray hit sections",
            )?,
            table(
                bytemuck::cast_slice(&meshes),
                mesh_room * std::mem::size_of::<GpuRtMesh>() as u64,
                storage,
                "ray hit meshes",
            )?,
            // At least one: an empty buffer has no address.
            table(
                bytemuck::cast_slice(if uvs.is_empty() { &[[0.0; 2]] } else { &uvs }),
                if capacity.is_some() {
                    vertex_room * 8
                } else {
                    0
                },
                storage,
                "ray hit UVs",
            )?,
        ];
        // At least one sphere: an empty buffer has no address.
        let crown_spheres = crowns.len() as u64;
        let crowns_buffer = table(
            bytemuck::cast_slice(if crowns.is_empty() {
                &[[0.0_f32; 8]]
            } else {
                &crowns
            }),
            0,
            storage,
            "ray crown spheres",
        )?;
        let hit_record = device.create_buffer_with_data(
            &[GpuRtScene {
                positions: positions_buffer.address(),
                indices: hit_indices.address(),
                sections: hit_data[0].address(),
                meshes: hit_data[1].address(),
                uvs: hit_data[2].address(),
                crowns: crowns_buffer.address(),
                crowns_tlas: 0,
            }],
            storage,
            MemoryCategory::Geometry,
            "ray hit record",
        )?;
        let hit_positions = if capacity.is_some() {
            HitPositions::Shared(Arc::new(GraphBuffer::new(positions_buffer)))
        } else {
            HitPositions::Graph(Box::new(GraphBuffer::new(positions_buffer)))
        };
        Ok(Self {
            hit_bytes: hit_positions.buffer().size()
                + hit_indices.size()
                + crowns_buffer.size()
                + hit_data.iter().map(|b| b.size()).sum::<u64>(),
            _crowns: Arc::new(crowns_buffer),
            crown_spheres,
            first_vertices: meshes.iter().map(|m| m.first_vertex).collect(),
            hit_positions,
            hit_data: hit_data.map(Arc::new),
            hit_indices: Arc::new(hit_indices),
            hit_record,
            triangles: cuts.iter().map(|c| c.indices.len() as u64 / 3).sum(),
            max_cut_error: cuts.iter().map(|c| c.error).fold(0.0, f32::max),
            blases,
            slots,
            dynamic,
            rebuild_every: rebuild_every(),
            skin_frames: AtomicU64::new(0),
            blas_addresses: Arc::new(blas_addresses),
            tlas: None,
            crowns_tlas: None,
            static_tlas: None,
            static_updates: std::cell::Cell::new(0),
            blas_ms: ms + start.elapsed().as_secs_f64() * 1e3,
            tlas_ms: 0.0,
            movers: None,
            materials: 0,
        })
    }

    /// The crowns' structure's address (D-114), 0 without crowns or before it is built.
    pub fn crowns_tlas_address(&self) -> u64 {
        self.crowns_tlas
            .as_ref()
            .map_or(0, AccelerationStructure::address)
    }

    /// The crowns' volumes' spheres' table's address (D-114: eight floats a sphere, as
    /// `shaders/crowns.slang` reads them), 0 without crowns.
    pub fn crowns_address(&self) -> u64 {
        if self.crown_spheres == 0 {
            0
        } else {
            self._crowns.address()
        }
    }

    /// A dynamic scene's tables (#220), for the worker that writes its new meshes' cuts;
    /// `None` for a scene built whole.
    pub(crate) fn tables(&self) -> Option<RayTables> {
        let HitPositions::Shared(positions) = &self.hit_positions else {
            return None;
        };
        Some(RayTables {
            positions: Arc::clone(positions),
            indices: Arc::clone(&self.hit_indices),
            sections: Arc::clone(&self.hit_data[0]),
            meshes: Arc::clone(&self.hit_data[1]),
            uvs: Arc::clone(&self.hit_data[2]),
            blas_addresses: Arc::clone(&self.blas_addresses),
            materials: self.materials,
        })
    }

    /// A dynamic scene's new mesh's structure (#220), over `triangles` triangles, kept by its
    /// slot `mesh` until it leaves ([`SceneRays::take_blas`]).
    pub(crate) fn set_blas(&mut self, mesh: u32, blas: AccelerationStructure, triangles: u64) {
        let slot = mesh as usize;
        if self.slots.len() <= slot {
            self.slots.resize_with(slot + 1, || None);
        }
        self.triangles += triangles;
        self.slots[slot] = Some((blas, triangles));
    }

    /// A dynamic scene's leaving mesh's structure (#220).
    pub(crate) fn take_blas(&mut self, mesh: u32) -> Option<AccelerationStructure> {
        let (blas, triangles) = self.slots.get_mut(mesh as usize)?.take()?;
        self.triangles -= triangles;
        Some(blas)
    }

    /// Puts `tlas` in the place of the top-level structure (#220: a dynamic scene's, which its
    /// worker built over the instances an edit leaves) and returns the one it replaces, which the
    /// frames in flight still trace.
    pub(crate) fn replace_tlas(
        &mut self,
        tlas: AccelerationStructure,
    ) -> Option<AccelerationStructure> {
        self.tlas.replace(tlas)
    }

    /// Makes the movers' structure (#79) for `count` of them: a top-level structure of its own
    /// that every frame rebuilds over their records ([`SceneRays::declare_movers`]), which the
    /// rays trace after the static one.
    pub(crate) fn add_movers(
        &mut self,
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        count: u32,
    ) -> Result<()> {
        let module = device.create_shader_module(
            &shaders.compile("meshlet.slang", "tlas_instances_main", ShaderStage::Compute)?,
            "mover TLAS instances",
        )?;
        let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (module, "tlas_instances_main"),
            push_constant_bytes: std::mem::size_of::<TlasPush>() as u32,
            name: "mover TLAS instances",
        });
        device.destroy_shader_module(module);
        let tlas = device.create_dynamic_tlas(count, "movers TLAS")?;
        self.movers = Some((tlas, pipeline?));
        Ok(())
    }

    /// The cuts' positions, which the skin pass rewrites for the skinned meshes (#165).
    pub(crate) fn hit_positions(&self) -> &GraphBuffer {
        match &self.hit_positions {
            HitPositions::Graph(b) => b,
            HitPositions::Shared(b) => b,
        }
    }

    /// Mesh `mesh`'s first vertex in [`SceneRays::hit_positions`].
    pub(crate) fn first_vertex(&self, mesh: u32) -> u32 {
        self.first_vertices[mesh as usize]
    }

    /// Declares the pass "skin/blas" that refits the skinned meshes' structures from the
    /// positions this frame's skin pass wrote (`positions`, the hit positions imported).
    /// Returns their storages, which the movers' top-level build reads; nothing without
    /// skinned meshes.
    pub(crate) fn declare_skin_blas<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        positions: BufferHandle,
    ) -> Vec<BufferHandle> {
        if self.dynamic.is_empty() {
            return Vec::new();
        }
        let storages: Vec<BufferHandle> = self
            .dynamic
            .iter()
            .map(|b| graph.import_buffer(b.storage()))
            .collect();
        let scratches: Vec<BufferHandle> = self
            .dynamic
            .iter()
            .map(|b| graph.import_buffer(b.scratch()))
            .collect();
        let mut pass = graph
            .pass("skin/blas")
            .buffer(positions, BufferAccess::BuildInput);
        for (&storage, &scratch) in storages.iter().zip(&scratches) {
            pass = pass
                .buffer(storage, BufferAccess::BuildWrite)
                .buffer(scratch, BufferAccess::BuildWrite);
        }
        // A refit keeps the tree built for the rest pose, whose boxes swell as the body leaves
        // it (a ragdoll fallen in a heap, a squashed slime) and slow the traces: each mesh is
        // built afresh every `rebuild_every` frames, in turn, so that most frames rebuild one.
        let frame = self.skin_frames.fetch_add(1, Ordering::Relaxed);
        let every = self.rebuild_every;
        let rebuild: Vec<bool> = (0..self.dynamic.len() as u64)
            .map(|k| every > 0 && (frame + k).is_multiple_of(every))
            .collect();
        let dynamic = &self.dynamic;
        pass.run(move |_, commands| {
            commands.update_dynamic_blases(dynamic, &rebuild);
            Ok(())
        });
        storages
    }

    /// The movers' structure as an earlier frame built it, for the passes tracing rays to read
    /// on a frame whose movers stand as they stood (#198); `None` without movers.
    pub(crate) fn movers_storage<'f>(&'f self, graph: &mut FrameGraph<'f>) -> Option<BufferHandle> {
        let (tlas, _) = self.movers.as_ref()?;
        Some(graph.import_buffer(tlas.storage()))
    }

    /// The movers' structure's address (0 without movers).
    pub fn movers_address(&self) -> u64 {
        self.movers.as_ref().map_or(0, |(t, _)| t.address())
    }

    /// Declares this frame's movers' structure (#79): their records from the instance table
    /// (`instances`, which this frame wrote; the movers `first..first + count`), then its
    /// build, which reads `blases` (the skinned meshes' structures refitted this frame, #165).
    /// Returns its storage, which the passes tracing rays declare; `None` without movers.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn declare_movers<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        instances: BufferHandle,
        instances_address: u64,
        first: u32,
        count: u32,
        origin: CellPos,
        blases: &[BufferHandle],
    ) -> Option<BufferHandle> {
        let (tlas, pipeline) = self.movers.as_ref()?;
        let records = graph.import_buffer(tlas.records());
        let storage = graph.import_buffer(tlas.storage());
        let scratch = graph.import_buffer(tlas.scratch());
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let push = TlasPush {
            instances: instances_address,
            blas: self.blas_addresses.address(),
            records: tlas.records().address(),
            rt_meshes: self.hit_data[1].address(),
            materials: self.materials,
            count,
            first,
            origin_cell: origin.cell.extend(0).to_array(),
            origin_local: origin.local.extend(0.0).to_array(),
        };
        graph
            .pass("movers/tlas instances")
            .buffer(instances, BufferAccess::ShaderRead(compute))
            .buffer(records, BufferAccess::ShaderWrite(compute))
            .run(move |_, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(pipeline, &push);
                commands.dispatch(count.div_ceil(64), 1, 1);
                Ok(())
            });
        let mut build = graph
            .pass("movers/tlas")
            .buffer(records, BufferAccess::BuildInput)
            .buffer(storage, BufferAccess::BuildWrite)
            .buffer(scratch, BufferAccess::BuildWrite);
        for &blas in blases {
            build = build.buffer(blas, BufferAccess::BuildInput);
        }
        build.run(move |_, commands| {
            commands.build_dynamic_tlas(tlas, count);
            Ok(())
        });
        Some(storage)
    }

    /// Builds the top-level structure over the `count` instances of `instances` (the
    /// scene's table, written): their records by a compute pass, then the build. The
    /// structure lives in the scene frame, `origin` at its zero (issue #93): rays start from
    /// `camera-relative + Frame::camera_in_scene`.
    pub(crate) fn build_tlas(
        &mut self,
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
        instances: &Buffer,
        count: u32,
        origin: CellPos,
        updatable: bool,
    ) -> Result<()> {
        let start = std::time::Instant::now();
        let module = device.create_shader_module(
            &shaders.compile("meshlet.slang", "tlas_instances_main", ShaderStage::Compute)?,
            "TLAS instances",
        )?;
        let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
            shader: (module, "tlas_instances_main"),
            push_constant_bytes: std::mem::size_of::<TlasPush>() as u32,
            name: "TLAS instances",
        });
        device.destroy_shader_module(module);
        let pipeline = pipeline?;
        // The crowns' volumes and the wood beside them (D-114): a structure of their own over the
        // same instances, every other one inactive in it (the pass told by its origin's fourth
        // cell), as they are inactive in the scene's. Built once: no edit moves a crown.
        if self.crown_spheres > 0 {
            let records = device.create_buffer(BufferDesc {
                size: u64::from(count.max(1)) * 64,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER
                    | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR,
                location: MemoryLocation::GpuOnly,
                category: MemoryCategory::Transfer,
                name: "crowns TLAS instance records",
            })?;
            let push = TlasPush {
                instances: instances.address(),
                blas: self.blas_addresses.address(),
                records: records.address(),
                rt_meshes: self.hit_data[1].address(),
                materials: self.materials,
                count,
                first: 0,
                origin_cell: origin.cell.extend(1).to_array(),
                origin_local: origin.local.extend(0.0).to_array(),
            };
            device.execute_compute_once(|commands| {
                commands.bind_pipeline(&pipeline);
                commands.push_constants(&pipeline, &push);
                commands.dispatch(count.div_ceil(64), 1, 1);
            })?;
            let tlas = device.build_tlas(records.address(), count, "crowns TLAS")?;
            // Its address into the hit record, where the rays read it (`RtScene::crowns_tlas`).
            device.write_buffer_staged(
                &self.hit_record,
                std::mem::offset_of!(GpuRtScene, crowns_tlas) as u64,
                bytemuck::bytes_of(&tlas.address()),
            )?;
            self.crowns_tlas = Some(tlas);
        }
        if updatable {
            // Static instances that change at run time (#323): the structure keeps its records
            // and its instance pass, and frames with edits update it in place.
            let tlas = device.create_updatable_tlas(count, "scene TLAS")?;
            let push = TlasPush {
                instances: instances.address(),
                blas: self.blas_addresses.address(),
                records: tlas.records().address(),
                rt_meshes: self.hit_data[1].address(),
                materials: self.materials,
                count,
                first: 0,
                origin_cell: origin.cell.extend(0).to_array(),
                origin_local: origin.local.extend(0.0).to_array(),
            };
            device.execute_compute_once(|commands| {
                commands.bind_pipeline(&pipeline);
                commands.push_constants(&pipeline, &push);
                commands.dispatch(count.div_ceil(64), 1, 1);
            })?;
            device.execute_compute_once(|commands| commands.build_dynamic_tlas(&tlas, count))?;
            self.static_tlas = Some((tlas, pipeline));
            self.tlas_ms = start.elapsed().as_secs_f64() * 1e3;
            return Ok(());
        }
        let records = device.create_buffer(BufferDesc {
            size: u64::from(count.max(1)) * 64,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR,
            location: MemoryLocation::GpuOnly,
            category: MemoryCategory::Transfer,
            name: "TLAS instance records",
        })?;
        let push = TlasPush {
            instances: instances.address(),
            blas: self.blas_addresses.address(),
            records: records.address(),
            rt_meshes: self.hit_data[1].address(),
            materials: self.materials,
            count,
            first: 0,
            origin_cell: origin.cell.extend(0).to_array(),
            origin_local: origin.local.extend(0.0).to_array(),
        };
        device.execute_compute_once(|commands| {
            commands.bind_pipeline(&pipeline);
            commands.push_constants(&pipeline, &push);
            commands.dispatch(count.div_ceil(64), 1, 1);
        })?;
        self.tlas = Some(device.build_tlas(records.address(), count, "scene TLAS")?);
        self.tlas_ms = start.elapsed().as_secs_f64() * 1e3;
        Ok(())
    }

    /// The address of the hit data's record (`RtScene` in `meshlet.slang`).
    pub fn hit_address(&self) -> u64 {
        self.hit_record.address()
    }

    /// The top-level structure's address, 0 before it is built.
    pub fn tlas_address(&self) -> u64 {
        match &self.static_tlas {
            Some((tlas, _)) => tlas.address(),
            None => self.tlas.as_ref().map_or(0, AccelerationStructure::address),
        }
    }

    /// The static structure's storage, in a scene whose static instances change (#323): the
    /// passes tracing rays declare it every frame, so a frame's update waits for the frames
    /// before it to finish tracing. `None` in other scenes.
    pub(crate) fn static_storage<'f>(&'f self, graph: &mut FrameGraph<'f>) -> Option<BufferHandle> {
        let (tlas, _) = self.static_tlas.as_ref()?;
        Some(graph.import_buffer(tlas.storage()))
    }

    /// Declares the update of the static structure over the static instances `first..=last`
    /// of `instances` (the table, which this frame's edits rewrote, #323): their records by the
    /// instance pass, then the structure updated in place, or built anew every
    /// [`STATIC_REBUILD_AFTER`] updates so its boxes fit again. Returns its storage, for the
    /// passes tracing rays to declare; `None` in a scene without static edits.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn declare_static_update<'f>(
        &'f self,
        graph: &mut FrameGraph<'f>,
        instances: BufferHandle,
        instances_address: u64,
        first: u32,
        last: u32,
        count: u32,
        origin: CellPos,
    ) -> Option<BufferHandle> {
        let (tlas, pipeline) = self.static_tlas.as_ref()?;
        let records = graph.import_buffer(tlas.records());
        let storage = graph.import_buffer(tlas.storage());
        let scratch = graph.import_buffer(tlas.scratch());
        let compute = vk::PipelineStageFlags2::COMPUTE_SHADER;
        let edited = last + 1 - first;
        let push = TlasPush {
            instances: instances_address,
            blas: self.blas_addresses.address(),
            records: tlas.records().address() + u64::from(first) * 64,
            rt_meshes: self.hit_data[1].address(),
            materials: self.materials,
            count: edited,
            first,
            origin_cell: origin.cell.extend(0).to_array(),
            origin_local: origin.local.extend(0.0).to_array(),
        };
        let updates = self.static_updates.get() + 1;
        if updates >= STATIC_REBUILD_AFTER {
            tlas.rebuild_next();
            self.static_updates.set(0);
        } else {
            self.static_updates.set(updates);
        }
        graph
            .pass("scene/static tlas instances")
            .buffer(instances, BufferAccess::ShaderRead(compute))
            .buffer(records, BufferAccess::ShaderWrite(compute))
            .run(move |_, commands| {
                commands.bind_pipeline(pipeline);
                commands.push_constants(pipeline, &push);
                commands.dispatch(edited.div_ceil(64), 1, 1);
                Ok(())
            });
        graph
            .pass("scene/static tlas")
            .buffer(records, BufferAccess::BuildInput)
            .buffer(storage, BufferAccess::BuildWrite)
            .buffer(scratch, BufferAccess::BuildWrite)
            .run(move |_, commands| {
                commands.build_dynamic_tlas(tlas, count);
                Ok(())
            });
        Some(storage)
    }

    /// Bytes of every structure.
    pub fn bytes(&self) -> u64 {
        self.blases
            .iter()
            .chain(self.slots.iter().flatten().map(|(b, _)| b))
            .map(AccelerationStructure::size)
            .sum::<u64>()
            + self.dynamic.iter().map(DynamicBlas::size).sum::<u64>()
            + self.tlas.as_ref().map_or(0, AccelerationStructure::size)
            + self.static_tlas.as_ref().map_or(0, |(t, _)| t.size())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ground's rays start by twice its cut's error; a ground named as such and traced whole
    /// starts just over 0 (the shader then adds its drawn levels' error), any other at 0.
    #[test]
    fn a_ground_traced_whole_still_starts_clear_of_its_far_levels() {
        assert_eq!(terrain_shadow_start(0.5, true), 1.0);
        assert_eq!(terrain_shadow_start(0.5, false), 1.0);
        assert!(terrain_shadow_start(0.0, true) > 0.0);
        assert_eq!(terrain_shadow_start(0.0, false), 0.0);
    }

    fn cluster(self_error: f32, parent_error: f32, triangles: u32) -> GpuMeshlet {
        GpuMeshlet {
            self_error,
            parent_error,
            triangle_count: triangles,
            ..GpuMeshlet::default()
        }
    }

    #[test]
    fn a_cut_within_an_error_is_the_coarsest_under_it_and_its_size_the_clusters() {
        // Two finest clusters under one of error 0.004, under a root of error 0.03.
        let vertices = |mut c: GpuMeshlet, n: u32| {
            c.vertex_count = n;
            c
        };
        let mesh = [
            vertices(cluster(0.0, 0.004, 100), 60),
            vertices(cluster(0.0, 0.004, 80), 50),
            vertices(cluster(0.004, 0.03, 90), 55),
            vertices(cluster(0.03, f32::INFINITY, 40), 30),
        ];
        assert_eq!(error_within(&mesh, 0.0), 0.0);
        assert_eq!(error_within(&mesh, 0.003), 0.0, "none under it: the finest");
        assert_eq!(error_within(&mesh, 0.01), 0.004);
        assert_eq!(error_within(&mesh, 0.03), 0.03, "at the limit counts");
        assert_eq!(
            error_within(&mesh, f32::INFINITY),
            0.03,
            "the roots at the most"
        );
        assert_eq!(error_within(&mesh, f32::NAN), 0.0);
        // Each cut covers the mesh once: its clusters' vertices and triangles.
        assert_eq!(cut_size(&mesh, 0.0), (110, 180));
        assert_eq!(cut_size(&mesh, 0.004), (55, 90));
        assert_eq!(cut_size(&mesh, 0.03), (30, 40));
        assert_eq!(cut_size(&mesh, 0.004).1, cut_triangles(&mesh, 0.004));
    }

    #[test]
    fn a_cut_takes_the_clusters_whose_errors_straddle_it() {
        // Two leaves (error 0) under a parent (error 1) under a root (error 2).
        let dag = [
            cluster(0.0, 1.0, 100),
            cluster(0.0, 1.0, 100),
            cluster(1.0, 2.0, 60),
            cluster(2.0, f32::INFINITY, 20),
        ];
        assert_eq!(cut_triangles(&dag, 0.0), 200);
        assert_eq!(cut_triangles(&dag, 1.0), 60);
        assert_eq!(cut_triangles(&dag, 2.0), 20);
        assert_eq!(cut_triangles(&dag, 5.0), 20);
    }
}
