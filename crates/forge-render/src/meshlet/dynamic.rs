//! A scene that takes and frees meshes as it runs (#220; `docs/research/planet-terrain.md`, "The
//! scene that takes and frees tiles in place").
//!
//! - **Room.** [`MeshletSceneBuilder::reserve_dynamic`] makes every table at a capacity: the
//!   cluster records, the mesh records, the instances, the page numbers, the rays' cuts. A
//!   shared [`Room`] hands out their free ranges, first fit.
//! - **Small meshes share pages** (#387, as a built scene's): a mesh whose clusters fill at most
//!   half a page takes no page of its own. Its bytes go into a page pinned for the small meshes,
//!   first fit; the page leaves with its last mesh. An authored city's props are thousands of
//!   meshes of a few kilobytes: a page each, their roots alone filled the pool.
//! - **The worker's side** ([`SceneEditor`], from [`MeshletScene::editor`]): a new mesh's
//!   cluster records, its record and its rays' cut go into ranges no frame reads, through
//!   staged copies beside the frames; its structure is built on the compute queue. Its root
//!   pages and the pages its first view wants are read there too, and the next top-level
//!   structure is built over the instances the edit leaves (a vacant slot masked out).
//!   [`SceneEditor::finish`] hands all this over as a [`SceneEdit`].
//! - **The frame's side** ([`MeshletScene::apply`], then the next frame's start): the pages join
//!   the residency, their roots pinned over the least needed pages and their first view's pages
//!   placed as room allows; the frame's "scene/edit" pass copies them, their page-table entries
//!   and the instances' records (a removed one vacant) before the culls; the new top-level
//!   structure takes over. Nothing moves, so the frames' lists stay valid.
//! - **Leaving.** What a removed instance or mesh held (its pages, its ranges, its structure,
//!   what it kept alive) is freed `FRAMES_IN_FLIGHT + 1` frames after the frame that removed it,
//!   when no frame reads it and the needs read back no longer name its pages.
//! - **Movers and skinned meshes** (#338) stay the frames': the movers' slots are the build's
//!   last, which the editor never writes (vacant in its top-level structure; the movers have
//!   their own), and its instances go after them. The meshes the movers show and the skinned
//!   ones (their pages pinned where the skin pass writes, their structures refitted in the frame)
//!   are never removed, and a skinned mesh is shown by movers only. The skin pass writes the
//!   rays' positions the editor writes its new meshes' into, in ranges of their own.
//! - **Promotions** (#338, [`SceneEditor::promote`]): an instance about to move (a door's leaf)
//!   is shown by a mover of the scene's pool ([`MeshletSceneBuilder::reserve_mover_pool`]) while
//!   it moves. The edit hides its record and the frame that publishes the edit shows the mover,
//!   at the same place; a demotion puts the record where the mover left it and hides the mover,
//!   on one frame too.

use std::any::Any;
use std::borrow::Cow;
use std::sync::Mutex;

use super::*;
use crate::raytrace::{Cut, RayTables};
use crate::streaming::{PageEdit, ResidentSet, read_sources};
use forge_gpu::{AccelerationStructure, BlasTriangles};

/// What a dynamic scene reserves room for ([`MeshletSceneBuilder::reserve_dynamic`], #220).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynamicCapacity {
    /// Meshes at once.
    pub meshes: u32,
    /// Instances at once.
    pub instances: u32,
    /// Cluster records over all meshes.
    pub meshlets: u32,
    /// Cluster pages over all meshes.
    pub pages: u32,
    /// With rays: the vertices of the meshes' cuts over all of them.
    pub ray_vertices: u32,
    /// With rays: the triangles of the meshes' cuts over all of them.
    pub ray_triangles: u32,
}

/// One side of an instance's fade ([`SceneEditor::set_instance_fade`]): measured from `centre`,
/// the crossing is half done with the camera `distance` metres away, across `band` metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InstanceFadeEdge {
    /// The point the distance is measured from. `None`: each pixel's own distance from the
    /// camera, so that one instance can stand on both sides, and two that swap at the same
    /// distance meet in one clean ring however their pieces are cut.
    pub centre: Option<CellPos>,
    /// How far from it the crossing is half done, metres.
    pub distance: f32,
    /// How wide the crossing is, metres.
    pub band: f32,
}

/// `InstanceFade` in the shader: per side the way from the instance's bounding sphere's centre to
/// the point measured from, and the distance (0: no such side), then the two bands, negative for
/// a side measured at each pixel.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuInstanceFade {
    comes: [f32; 4],
    goes: [f32; 4],
    comes_band: f32,
    goes_band: f32,
    pad: [f32; 2],
}

const _: () = assert!(std::mem::size_of::<GpuInstanceFade>() == 48);

/// A table's free ranges, first fit.
#[derive(Debug)]
pub(crate) struct Ranges {
    /// (start, length), by start, none touching another.
    free: Vec<(u32, u32)>,
    /// One past the highest entry ever handed out.
    high: u32,
}

impl Ranges {
    /// A table of `capacity` entries whose first `used` are taken.
    pub(crate) fn new(capacity: u32, used: u32) -> Self {
        Self {
            free: if used < capacity {
                vec![(used, capacity - used)]
            } else {
                Vec::new()
            },
            high: used,
        }
    }

    /// The first free range of `len` entries; `None` when none is that long.
    pub(crate) fn take(&mut self, len: u32) -> Option<u32> {
        if len == 0 {
            return Some(0);
        }
        let i = self.free.iter().position(|&(_, l)| l >= len)?;
        let (start, l) = self.free[i];
        if l == len {
            self.free.remove(i);
        } else {
            self.free[i] = (start + len, l - len);
        }
        self.high = self.high.max(start + len);
        Some(start)
    }

    /// The entries taken under the highest ever handed out.
    fn taken(&self) -> u32 {
        let free: u32 = self
            .free
            .iter()
            .map(|&(start, len)| len.min(self.high.saturating_sub(start)))
            .sum();
        self.high - free
    }

    /// Whether [`Ranges::take`] would find `len` entries.
    fn fits(&self, len: u32) -> bool {
        len == 0 || self.free.iter().any(|&(_, l)| l >= len)
    }

    /// Gives back `len` entries from `start`.
    pub(crate) fn give(&mut self, start: u32, len: u32) {
        if len == 0 {
            return;
        }
        let i = self.free.partition_point(|&(s, _)| s < start);
        self.free.insert(i, (start, len));
        if i + 1 < self.free.len() && start + len == self.free[i + 1].0 {
            self.free[i].1 += self.free[i + 1].1;
            self.free.remove(i + 1);
        }
        if i > 0 && self.free[i - 1].0 + self.free[i - 1].1 == start {
            self.free[i - 1].1 += self.free[i].1;
            self.free.remove(i);
        }
    }
}

/// Every table's free ranges, shared by the scene (which gives back) and its editor (which
/// takes).
#[derive(Debug)]
struct Room {
    meshes: Ranges,
    instances: Ranges,
    meshlets: Ranges,
    pages: Ranges,
    ray_vertices: Ranges,
    ray_triangles: Ranges,
    /// The root pages the page pool can still pin. A mesh is refused here, in the editor, when its
    /// roots don't fit: past this point an edit has been promised to whoever built it, and the
    /// streaming that fails on it leaves the editor's view of the scene wrong.
    root_room: u32,
    /// The pages the small meshes share (#387), in the order they were opened.
    shared: Vec<SharedPage>,
}

/// A page the small meshes of a dynamic scene share (#387): pinned like a root, a mesh's bytes
/// at an offset of it.
#[derive(Debug)]
struct SharedPage {
    /// Its number in the scene's page table.
    page: u32,
    /// Its free bytes.
    free: Ranges,
    /// The meshes in it: it leaves with the last.
    meshes: u32,
    /// Whether an edit that pins it was finished ([`SceneEditor::finish`]): until then every
    /// edit writing into it brings it, so an edit lost on the way leaves it usable.
    sent: bool,
}

/// The share of a streamed scene's page pool its meshes' roots may pin, numerator and
/// denominator: the rest keeps some room for the pages that refine them. Close to the whole pool:
/// a large streamed world's roots alone come near it, and refusing them costs more than the
/// refinement they crowd out.
const ROOT_POOL_SHARE: (u32, u32) = (31, 32);

/// The root pages a dynamic scene's meshes may still pin in a pool of `pool_pages` already
/// holding `pinned` pinned pages: up to the share, or what the pool has left for a scene built
/// past the share.
pub(super) fn root_room(pool_pages: u32, pinned: usize) -> u32 {
    let share = u64::from(pool_pages) * u64::from(ROOT_POOL_SHARE.0) / u64::from(ROOT_POOL_SHARE.1);
    let limit = if pinned as u64 >= share {
        u64::from(pool_pages)
    } else {
        share
    };
    limit.saturating_sub(pinned as u64) as u32
}

/// Where a mesh lies in the tables: (first, count) of its cluster records, its pages, its
/// rays' vertices and triangles; and the root pages it pins. A small mesh has no page and no
/// root of its own: `shared` is the page it shares, its bytes' offset there and how many.
#[derive(Clone, Copy, Debug, Default)]
struct MeshRanges {
    meshlets: (u32, u32),
    pages: (u32, u32),
    ray_vertices: (u32, u32),
    ray_triangles: (u32, u32),
    roots: u32,
    shared: Option<(u32, u32, u32)>,
}

impl Room {
    /// The tables a mesh takes ranges of beside its slot: its cluster records, its pages, its
    /// rays' vertices and triangles.
    fn mesh_table(&mut self, k: usize) -> &mut Ranges {
        match k {
            0 => &mut self.meshlets,
            1 => &mut self.pages,
            2 => &mut self.ray_vertices,
            _ => &mut self.ray_triangles,
        }
    }

    /// A mesh slot and ranges of `sizes` entries of each of [`Room::mesh_table`]'s tables, and
    /// room for `roots` pinned root pages; the name of the first table without room otherwise,
    /// nothing taken.
    fn take_mesh(
        &mut self,
        sizes: [u32; 4],
        roots: u32,
    ) -> std::result::Result<(u32, MeshRanges), &'static str> {
        const NAMES: [&str; 4] = [
            "cluster records",
            "pages",
            "rays' vertices",
            "rays' triangles",
        ];
        if self.root_room < roots {
            return Err("root pages");
        }
        let Some(slot) = self.meshes.take(1) else {
            return Err("meshes");
        };
        let mut firsts = [0; 4];
        for k in 0..4 {
            match self.mesh_table(k).take(sizes[k]) {
                Some(first) => firsts[k] = first,
                None => {
                    self.meshes.give(slot, 1);
                    for j in 0..k {
                        self.mesh_table(j).give(firsts[j], sizes[j]);
                    }
                    return Err(NAMES[k]);
                }
            }
        }
        self.root_room -= roots;
        Ok((
            slot,
            MeshRanges {
                meshlets: (firsts[0], sizes[0]),
                pages: (firsts[1], sizes[1]),
                ray_vertices: (firsts[2], sizes[2]),
                ray_triangles: (firsts[3], sizes[3]),
                roots,
                shared: None,
            },
        ))
    }

    /// Gives back mesh slot `slot`'s ranges and its root pages' room, and a small mesh's bytes:
    /// returns the shared page its going emptied, which is no longer one ([`Room::give_shared`]).
    fn give_mesh(&mut self, slot: u32, r: &MeshRanges) -> Option<u32> {
        self.meshes.give(slot, 1);
        self.meshlets.give(r.meshlets.0, r.meshlets.1);
        self.pages.give(r.pages.0, r.pages.1);
        self.ray_vertices.give(r.ray_vertices.0, r.ray_vertices.1);
        self.ray_triangles
            .give(r.ray_triangles.0, r.ray_triangles.1);
        self.root_room = self.root_room.saturating_add(r.roots);
        r.shared
            .and_then(|(page, at, bytes)| self.give_shared(page, at, bytes))
    }

    /// Whether [`Room::take_shared`] would find `bytes`.
    fn shared_fits(&self, bytes: u32) -> bool {
        self.shared.iter().any(|s| s.free.fits(bytes)) || (self.root_room > 0 && self.pages.fits(1))
    }

    /// `bytes` of a page the small meshes share: the page, the offset in it, and whether the
    /// page is new, to be pinned. The first page with room, or a new one, which takes a page
    /// number and a root page's room; the name of what is short otherwise, nothing taken.
    fn take_shared(&mut self, bytes: u32) -> std::result::Result<(u32, u32, bool), &'static str> {
        debug_assert!(bytes as usize <= PAGE_SIZE);
        for s in &mut self.shared {
            if let Some(at) = s.free.take(bytes) {
                s.meshes += 1;
                return Ok((s.page, at, false));
            }
        }
        if self.root_room == 0 {
            return Err("root pages");
        }
        let Some(page) = self.pages.take(1) else {
            return Err("pages");
        };
        self.root_room -= 1;
        let mut free = Ranges::new(PAGE_SIZE as u32, 0);
        let at = free.take(bytes).expect("a small mesh fits a page");
        self.shared.push(SharedPage {
            page,
            free,
            meshes: 1,
            sent: false,
        });
        Ok((page, at, true))
    }

    /// Gives back a small mesh's `bytes` at `at` of shared page `page`. Returns the page when
    /// the mesh was its last: its number and its root's room are given back, and the streamer
    /// is to release it.
    fn give_shared(&mut self, page: u32, at: u32, bytes: u32) -> Option<u32> {
        let i = self.shared.iter().position(|s| s.page == page)?;
        let s = &mut self.shared[i];
        s.free.give(at, bytes);
        s.meshes -= 1;
        if s.meshes > 0 {
            return None;
        }
        self.shared.remove(i);
        self.pages.give(page, 1);
        self.root_room = self.root_room.saturating_add(1);
        Some(page)
    }

    /// The pages the small meshes share, and the bytes taken in them.
    fn shared_use(&self) -> (u32, u64) {
        let free: u64 = self
            .shared
            .iter()
            .flat_map(|s| &s.free.free)
            .map(|&(_, l)| u64::from(l))
            .sum();
        (
            self.shared.len() as u32,
            (self.shared.len() * PAGE_SIZE) as u64 - free,
        )
    }
}

/// A mesh of a dynamic scene, as the scene keeps it.
struct LiveMesh {
    record: GpuMesh,
    /// Its finest-level clusters.
    finest: u32,
    ranges: MeshRanges,
}

/// An instance of a dynamic scene, as the scene keeps it.
struct LiveInstance {
    mesh: u32,
    /// What it keeps alive ([`SceneEditor::keep`]).
    kept: Vec<Box<dyn Any + Send>>,
}

/// A mesh an edit brings: its slot, how the scene keeps it, and its structure and that
/// structure's triangles (with rays).
struct AddedMesh {
    slot: u32,
    mesh: LiveMesh,
    blas: Option<(AccelerationStructure, u64)>,
}

/// What the first editor starts from ([`MeshletScene::editor`]): every slot's instance record,
/// and every mesh's record and highest section, as built (a mover's slot vacant, a skinned
/// mesh's none); the movers' slots, and the meshes it may not remove.
struct EditorSeed {
    instances: Vec<GpuInstance>,
    meshes: Vec<Option<(GpuMesh, u32)>>,
    movers: std::ops::Range<u32>,
    held: Vec<bool>,
}

/// Something that leaves once no frame reads it.
enum Leaving {
    Instance(u32, LiveInstance),
    Mesh(u32, Box<LiveMesh>),
    /// A top-level structure replaced, an edit's staging buffer.
    Item(Box<dyn Any + Send>),
}

/// An edit taken in by [`MeshletScene::apply`], published at the next frame's start.
pub(super) struct Applied {
    pub(super) staging: Buffer,
    /// Copies from `staging`: (source offset, destination offset, bytes) into the pool, the
    /// page table and the instance table.
    pub(super) pool: Vec<(u64, u64, u64)>,
    pub(super) table: Vec<(u64, u64, u64)>,
    pub(super) instances: Vec<(u64, u64, u64)>,
    tlas: Option<AccelerationStructure>,
    instance_high: u32,
    page_high: u32,
    meshes: Vec<AddedMesh>,
    added: Vec<(u32, LiveInstance)>,
    removed_instances: Vec<u32>,
    removed_meshes: Vec<u32>,
    promotions: Vec<Promotion>,
    demotions: Vec<u32>,
    /// Where it changes what stands.
    ring_changes: Vec<(DVec3, f64)>,
}

/// An instance promoted to a pool's mover by an edit (#338): the mover, the instance and its
/// record (the mover's template), its mesh's bounds, and where it stands.
struct Promotion {
    mover: u32,
    instance: u32,
    template: GpuInstance,
    bounds: Vec4,
    at: MoverTransform,
}

/// A dynamic scene's own state (#220).
pub(super) struct SceneDynamic {
    room: Arc<Mutex<Room>>,
    meshes: Vec<Option<LiveMesh>>,
    instances: Vec<Option<LiveInstance>>,
    /// Edits applied since the last frame began.
    staged: Vec<Applied>,
    /// The edits this frame publishes: the copies its "scene/edit" pass makes.
    pub(super) this_frame: Vec<Applied>,
    /// What leaves, from which frame on.
    leaving: Vec<(u64, Leaving)>,
    /// Where the edits changed what stands, for the shadow rings (D-108): bounding spheres.
    pub(super) ring_changes: RefCell<Vec<(DVec3, f64)>>,
    /// The last frame begun.
    frame: u64,
    /// What the first editor starts from.
    seed: Option<EditorSeed>,
    capacity: DynamicCapacity,
    /// What the movers' instances keep alive, as long as the scene.
    _kept: Vec<Box<dyn Any + Send>>,
    /// Whether its instances can fade ([`MeshletSceneBuilder::reserve_instance_fades`]).
    fades_wanted: bool,
    /// Per instance slot, its fade (`InstanceFade`): made with the editor, written by it.
    pub(super) fades: Option<Arc<Buffer>>,
}

/// What an instance of `mesh` adds to the scene's triangles, finest clusters, work bound and
/// clusters over all instances.
fn instance_counts(mesh: &LiveMesh) -> [i64; 4] {
    [
        i64::from(mesh.record.triangle_count),
        i64::from(mesh.finest),
        i64::from(mesh.record.work_bound()),
        i64::from(mesh.record.meshlet_count),
    ]
}

/// What [`MeshletSceneBuilder::build_with`] gives a dynamic scene: its meshes and instances as
/// built, where each lies.
pub(super) struct DynamicSeed<'a> {
    pub capacity: DynamicCapacity,
    /// The root pages the page pool can still pin ([`root_room`]); `u32::MAX` when the scene's
    /// pages are all resident.
    pub root_room: u32,
    /// The pages pinned at the build, whatever their order: a removed mesh gives back the room
    /// of those among its own.
    pub pinned: &'a [u32],
    pub fades: bool,
    pub meshes: &'a [GpuMesh],
    pub mesh_finest: &'a [u32],
    pub mesh_sections: &'a [u32],
    /// Per mesh, its first page; `page_count` pages in all, the meshes' own the first
    /// `owned_pages` (the last mesh's end), the small meshes' shared pages after them (#387),
    /// which no mesh's removal frees.
    pub mesh_pages: &'a [u32],
    pub page_count: u32,
    pub owned_pages: u32,
    /// Per mesh, its rays' vertices and triangles (first, count each); empty without rays.
    pub ray_ranges: &'a [(u32, u32, u32, u32)],
    pub instances: &'a [GpuInstance],
    pub kept: Vec<(usize, Box<dyn Any + Send>)>,
    /// The movers' slots ([`MeshletSceneBuilder::reserve_movers`]), the build's last
    /// instances: the CPU writes them every frame, the editor never.
    pub movers: std::ops::Range<u32>,
    /// Per mesh, whether it is skinned ([`MeshletSceneBuilder::add_skinned_mesh`]): its pages
    /// pinned where the skin pass writes them and, unless its rays keep it as cooked
    /// (`MeshletSceneBuilder::set_skin_rays`), its structure refitted in the frame.
    pub skinned: Vec<bool>,
}

impl SceneDynamic {
    pub(super) fn new(seed: DynamicSeed<'_>) -> Self {
        let c = seed.capacity;
        let ray_used = seed
            .ray_ranges
            .last()
            .map_or((0, 0), |r| (r.0 + r.1, r.2 + r.3));
        let room = Room {
            meshes: Ranges::new(c.meshes, seed.meshes.len() as u32),
            instances: Ranges::new(c.instances, seed.instances.len() as u32),
            meshlets: Ranges::new(
                c.meshlets,
                seed.meshes
                    .iter()
                    .map(|m| m.meshlet_offset + m.meshlet_count)
                    .max()
                    .unwrap_or(0),
            ),
            pages: Ranges::new(c.pages, seed.page_count),
            ray_vertices: Ranges::new(c.ray_vertices, ray_used.0),
            ray_triangles: Ranges::new(c.ray_triangles, ray_used.1),
            root_room: seed.root_room,
            shared: Vec::new(),
        };
        let mut pinned = seed.pinned.to_vec();
        pinned.sort_unstable();
        let meshes = seed
            .meshes
            .iter()
            .enumerate()
            .map(|(m, record)| {
                let first = seed.mesh_pages[m];
                let end = seed
                    .mesh_pages
                    .get(m + 1)
                    .copied()
                    .unwrap_or(seed.owned_pages);
                let rays = seed.ray_ranges.get(m).copied().unwrap_or_default();
                Some(LiveMesh {
                    record: *record,
                    finest: seed.mesh_finest[m],
                    ranges: MeshRanges {
                        meshlets: (record.meshlet_offset, record.meshlet_count),
                        pages: (first, end - first),
                        ray_vertices: (rays.0, rays.1),
                        ray_triangles: (rays.2, rays.3),
                        roots: (pinned.partition_point(|&p| p < end)
                            - pinned.partition_point(|&p| p < first))
                            as u32,
                        shared: None,
                    },
                })
            })
            .collect();
        // The movers' slots are no live instance: the editor neither moves nor frees them.
        let movers = seed.movers.clone();
        let mut instances: Vec<Option<LiveInstance>> = seed
            .instances
            .iter()
            .enumerate()
            .map(|(slot, i)| {
                (!movers.contains(&(slot as u32))).then(|| LiveInstance {
                    mesh: i.mesh,
                    kept: Vec::new(),
                })
            })
            .collect();
        // The meshes the movers show or the skin pass bends: never removed by an edit.
        let mut held = seed.skinned.clone();
        held.resize(seed.meshes.len(), false);
        for slot in movers.clone() {
            held[seed.instances[slot as usize].mesh as usize] = true;
        }
        // What a mover's instance keeps alive lives as long as the scene.
        let mut kept = Vec::new();
        for (instance, item) in seed.kept {
            match instances.get_mut(instance) {
                Some(Some(live)) => live.kept.push(item),
                _ => kept.push(item),
            }
        }
        Self {
            room: Arc::new(Mutex::new(room)),
            meshes,
            instances,
            staged: Vec::new(),
            this_frame: Vec::new(),
            ring_changes: RefCell::new(Vec::new()),
            leaving: Vec::new(),
            frame: 0,
            // The editor's structure masks the movers' slots out (the movers' own structure holds
            // them), and it adds no instance of a skinned mesh (its structure is refitted in the
            // frame, which the editor's build off the frames would race).
            seed: Some(EditorSeed {
                instances: seed
                    .instances
                    .iter()
                    .enumerate()
                    .map(|(slot, &i)| {
                        if movers.contains(&(slot as u32)) {
                            vacant()
                        } else {
                            i
                        }
                    })
                    .collect(),
                meshes: seed
                    .meshes
                    .iter()
                    .zip(seed.mesh_sections)
                    .enumerate()
                    .map(|(m, (r, &s))| {
                        (!seed.skinned.get(m).copied().unwrap_or(false)).then_some((*r, s))
                    })
                    .collect(),
                movers,
                held,
            }),
            capacity: c,
            _kept: kept,
            fades_wanted: seed.fades,
            fades: None,
        }
    }
}

impl MeshletSceneBuilder {
    /// Room for what the builder holds `times` over (#338): its meshes, instances, cluster
    /// records and pages, and its rays' cuts bounded by every level's vertices and triangles
    /// (a cut never takes more). For [`Self::reserve_dynamic`] when the scene starts with a good
    /// share of what it will hold.
    pub fn dynamic_capacity(&self, times: u32) -> DynamicCapacity {
        let times = times.max(1);
        let vertices: u64 = self
            .meshlets
            .iter()
            .map(|m| u64::from(m.vertex_count))
            .sum();
        let triangles: u64 = self
            .meshlets
            .iter()
            .map(|m| u64::from(m.triangle_count))
            .sum();
        let grown = |n: u64| (n * u64::from(times)).min(u64::from(u32::MAX)) as u32;
        DynamicCapacity {
            meshes: grown(self.meshes.len() as u64),
            instances: grown(self.instances.len() as u64),
            meshlets: grown(self.meshlets.len() as u64),
            pages: grown(self.store.sources.len() as u64),
            ray_vertices: grown(vertices),
            ray_triangles: grown(triangles),
        }
    }

    /// Fails unless a dynamic scene can be built as this builder stands (#220).
    pub(super) fn check_dynamic(
        &self,
        capacity: DynamicCapacity,
        residency: Residency,
    ) -> Result<()> {
        let fail = |what: String| Err(GpuError::Unsupported(format!("a dynamic scene {what}")));
        if !matches!(residency, Residency::Streamed(_)) {
            return fail("streams its pages".into());
        }
        // Movers and skinned meshes are the frames' (#338): the editor leaves the movers' slots
        // and the meshes they show alone. A skinned mesh is shown by movers only: its structure
        // is refitted in the frame, which the editor's structure, built off the frames, would
        // race.
        let first_mover = self.movers.unwrap_or(self.instances.len() as u32) as usize;
        if let Some(i) = self.instances[..first_mover]
            .iter()
            .position(|i| self.skins.iter().any(|s| s.mesh == i.mesh))
        {
            return fail(format!(
                "shows its skinned meshes by movers only (instance {i} is none)"
            ));
        }
        let counts = [
            ("meshes", self.meshes.len(), capacity.meshes),
            ("instances", self.instances.len(), capacity.instances),
            ("cluster records", self.meshlets.len(), capacity.meshlets),
            ("pages", self.store.sources.len(), capacity.pages),
        ];
        for (what, count, room) in counts {
            if count > room as usize {
                return fail(format!("of room for {room} {what} built with {count}"));
            }
        }
        Ok(())
    }
}

/// A new mesh of an edit in progress, as the editor made it.
struct NewMesh {
    slot: u32,
    record: GpuMesh,
    finest: u32,
    ranges: MeshRanges,
    /// Its cluster records, its pages numbered as the scene numbers them.
    meshlets: Vec<GpuMeshlet>,
    sources: Vec<PageSource>,
    /// Per page, the pages holding a parent of its clusters (the scene's numbers).
    parents: Vec<Vec<u32>>,
    root_pages: u32,
    cut: Option<Cut>,
    /// A small mesh's bytes for its shared page (`ranges.shared`).
    small: Option<Vec<u8>>,
}

/// How the rays take a dynamic scene's new mesh ([`SceneEditor::add_mesh`]).
#[derive(Clone, Copy, Debug)]
pub struct MeshRays {
    /// The most triangles of its cut ([`MeshletSceneBuilder::set_ray_budget`]).
    pub budget: u32,
    /// The most its cut's clusters may err, in the mesh's own metres: the coarsest cut within
    /// it is taken (coarser still where `budget` asks). 0: the finest. An authored world's rays
    /// held every mesh's finest triangles, the larger half of its geometry's memory; a shadow
    /// ray starts 2 cm off its surface at the least, and twice its cut's error times its
    /// instance's scale beyond that, so a centimetre shows nowhere on an instance at scale 1.
    /// A host whose instances are larger divides by their largest scale: at scale 5 the same
    /// cut starts the shadows 10 cm off, and contact shadows go. The error is each level's
    /// against the one below (`raytrace::error_within`), not the distance from the finest.
    pub error: f32,
    /// Whether it is ground to the rays ([`MeshletSceneBuilder::set_ray_terrain`]).
    pub terrain: bool,
}

impl MeshRays {
    /// The error its cut of `mesh` is made at.
    fn cut_error(&self, mesh: &MeshletMesh) -> f32 {
        raytrace::cut_error(&[&mesh.meshlets], self.budget)
            .max(raytrace::error_within(&mesh.meshlets, self.error))
    }

    /// The vertices and the triangles its cut of `mesh` takes of a dynamic scene's tables
    /// ([`DynamicCapacity::ray_vertices`], [`DynamicCapacity::ray_triangles`]): what
    /// [`SceneEditor::add_mesh`] will ask for.
    pub fn cut_size(&self, mesh: &MeshletMesh) -> (u32, u32) {
        let (vertices, triangles) = raytrace::cut_size(&mesh.meshlets, self.cut_error(mesh));
        (
            vertices.min(u64::from(u32::MAX)) as u32,
            triangles.min(u64::from(u32::MAX)) as u32,
        )
    }
}

/// The top-level structure's inputs the editor keeps: its own copy of the instance table, the
/// records the instance pass writes, and that pass.
struct EditorTlas {
    instances: Buffer,
    records: Buffer,
    pipeline: Pipeline,
}

/// The worker's side of a dynamic scene (#220; see the module notes): it adds and removes
/// meshes and instances, then [`SceneEditor::finish`] hands the edit to the frames
/// ([`MeshletScene::apply`]).
pub struct SceneEditor {
    device: Arc<Device>,
    room: Arc<Mutex<Room>>,
    meshlets: Arc<Buffer>,
    meshes: Arc<Buffer>,
    rays: Option<RayTables>,
    tlas: Option<EditorTlas>,
    origin: CellPos,
    material_count: u32,
    /// Per instance slot, its record as the edits leave it (a vacant slot's flagged).
    instances: Vec<GpuInstance>,
    /// Per mesh slot, its record and its highest section, while it is in the scene and may be
    /// instanced (not a skinned mesh).
    mesh_records: Vec<Option<(GpuMesh, u32)>>,
    /// Per mesh slot this editor filled, the bytes it keeps resident
    /// ([`SceneEditor::mesh_pinned_bytes`]).
    pinned_bytes: Vec<u64>,
    /// Whether small meshes share pages (#387): `FORGE_NO_PAGE_PACKING=1` gives each its own.
    pack: bool,
    /// The movers' slots, which the frames' CPU writes: no edit touches them.
    movers: std::ops::Range<u32>,
    /// Per mesh slot of the build, whether a mover shows it or it is skinned: no edit removes it.
    held: Vec<bool>,
    /// The edits finished so far: an [`EditMark`] is of one edit.
    edits: u64,
    /// The edit in progress.
    new_meshes: Vec<NewMesh>,
    added: Vec<u32>,
    /// Slots changed in place: moved, hidden or shown, retextured.
    modified: Vec<u32>,
    /// Where the instances the edit moved stood.
    moved_from: Vec<(DVec3, f64)>,
    kept: Vec<(u32, Box<dyn Any + Send>)>,
    removed_instances: Vec<u32>,
    removed_meshes: Vec<u32>,
    /// The scene's pool's free movers (#338), shared with the frames, which give them back.
    pool: Option<Arc<Mutex<Vec<u32>>>>,
    /// The pool's movers this editor promoted: the instance each shows and the visibility bits
    /// it gets back.
    promoted: HashMap<u32, (u32, u32)>,
    /// The edit's promotions and demotions.
    promotions: Vec<Promotion>,
    demotions: Vec<u32>,
    /// Per instance slot, its fade (`InstanceFade`), in a scene whose instances can fade.
    fades: Option<Arc<Buffer>>,
    /// The fades the edit in progress sets, which [`Self::finish`] writes: into slots no frame
    /// reads, as a slot comes back only once the frames that showed it are done.
    pending_fades: Vec<(u32, GpuInstanceFade)>,
}

/// Where an edit in progress stood ([`SceneEditor::mark`]): what it had added by then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditMark {
    edit: u64,
    meshes: usize,
    instances: usize,
}

/// An edit [`SceneEditor::finish`] made, for [`MeshletScene::apply`].
pub struct SceneEdit {
    staging: Buffer,
    pages: PageEdit,
    /// Where the edit's page-table entries go in `staging`.
    table_at: u64,
    instance_copies: Vec<(u64, u64, u64)>,
    tlas: Option<AccelerationStructure>,
    instance_high: u32,
    page_high: u32,
    meshes: Vec<AddedMesh>,
    added: Vec<(u32, LiveInstance)>,
    removed_instances: Vec<u32>,
    removed_meshes: Vec<u32>,
    promotions: Vec<Promotion>,
    demotions: Vec<u32>,
    /// Where it changes what stands, for the shadow rings.
    ring_changes: Vec<(DVec3, f64)>,
    /// Pages its new meshes' first view wants, loaded with them.
    pub preloaded: u32,
}

impl SceneEdit {
    /// Meshes it brings.
    pub fn meshes_added(&self) -> usize {
        self.meshes.len()
    }

    /// The instances and the meshes it takes out, those it brings itself among them
    /// ([`SceneEditor::give_back`]).
    pub fn removed(&self) -> (usize, usize) {
        (self.removed_instances.len(), self.removed_meshes.len())
    }
}

/// Fails with "out of room for `what`".
fn no_room<T>(what: &str) -> Result<T> {
    Err(GpuError::Unsupported(format!(
        "the dynamic scene is out of room for {what}"
    )))
}

impl SceneEditor {
    /// Adds `mesh`, its rays cut as `rays` says: its records and its cut go into free ranges of
    /// the scene's tables. Fails when a table has no room for it.
    pub fn add_mesh(&mut self, mesh: &MeshletMesh, rays: MeshRays) -> Result<MeshId> {
        // A small mesh's bytes, for a page it shares (#387).
        let small = match self.pack {
            true => {
                super::small_mesh_bytes(&mesh.meshlets, (0, mesh.page_count), mesh.uvs, || {
                    if mesh.page_file.is_none() || !mesh.pages.is_empty() {
                        return Ok(Cow::Borrowed(mesh.pages.as_slice()));
                    }
                    let sources = PageSource::of_mesh(mesh, |_| PageSource::Absent);
                    read_sources(sources.iter(), &[]).map(Cow::Owned)
                })?
                // A mesh with no cluster has nothing to share a page for.
                .filter(|(bytes, _)| !bytes.is_empty())
            }
            false => None,
        };
        // Before its pages' copy and its rays' cut, the slow parts: a world short of room asks
        // again and again.
        {
            let room = self.room.lock().expect("the room");
            let fits = match &small {
                Some((bytes, _)) => room.shared_fits(bytes.len() as u32),
                None => room.root_room >= mesh.root_pages,
            };
            if !fits {
                return no_room("root pages");
            }
        }
        // Its pages as a store of their own, numbered from 0, for its cut.
        let shared = (mesh.page_file.is_none() || !mesh.pages.is_empty())
            .then(|| Arc::new(mesh.pages.clone()));
        let sources = PageSource::of_mesh(mesh, |at| PageSource::Shared {
            bytes: Arc::clone(shared.as_ref().expect("pages in memory")),
            at,
        });
        let cut = match &self.rays {
            Some(_) => {
                let store = PageStore {
                    memory: Arc::default(),
                    sources: sources.clone(),
                };
                let mut cut = raytrace::mesh_cut_at(
                    &mesh.meshlets,
                    &store,
                    rays.cut_error(mesh),
                    rays.budget,
                    mesh.uvs,
                )?;
                if rays.terrain {
                    cut.shadow_start = raytrace::terrain_shadow_start(cut.error, true);
                }
                Some(cut)
            }
            None => None,
        };
        let (vertices, triangles) = cut.as_ref().map_or((0, 0), |c| {
            (c.positions.len() as u32, c.indices.len() as u32 / 3)
        });
        // A small mesh: no page and no root of its own, its bytes in a shared page.
        let (pages, roots) = match &small {
            Some(_) => (0, 0),
            None => (mesh.page_count, mesh.root_pages),
        };
        let sizes = [mesh.meshlets.len() as u32, pages, vertices, triangles];
        let taken = {
            let mut room = self.room.lock().expect("the room");
            room.take_mesh(sizes, roots)
                .and_then(|(slot, mut ranges)| match &small {
                    None => Ok((slot, ranges)),
                    Some((bytes, _)) => match room.take_shared(bytes.len() as u32) {
                        Ok((page, at, _)) => {
                            ranges.shared = Some((page, at, bytes.len() as u32));
                            Ok((slot, ranges))
                        }
                        Err(what) => {
                            room.give_mesh(slot, &ranges);
                            Err(what)
                        }
                    },
                })
        };
        let (slot, ranges) = match taken {
            Ok(taken) => taken,
            Err(what) => return no_room(what),
        };
        let (record, finest, sections) = mesh_record(mesh, ranges.meshlets.0);
        let pinned_bytes = match &small {
            Some((bytes, _)) => bytes.len() as u64,
            None => u64::from(mesh.root_pages) * PAGE_SIZE as u64,
        };
        let new = match (small, ranges.shared) {
            (Some((bytes, starts)), Some((page, at, _))) => NewMesh {
                slot,
                record,
                finest,
                ranges,
                // Every cluster in the shared page, its children too: always resident.
                meshlets: mesh
                    .meshlets
                    .iter()
                    .map(|m| GpuMeshlet {
                        page,
                        payload: m.payload + at + starts[m.page as usize],
                        child_page: if m.child_page == PAGE_NONE {
                            PAGE_NONE
                        } else {
                            page
                        },
                        ..*m
                    })
                    .collect(),
                sources: Vec::new(),
                parents: Vec::new(),
                root_pages: 0,
                cut,
                small: Some(bytes),
            },
            _ => {
                let page_base = ranges.pages.0;
                NewMesh {
                    slot,
                    record,
                    finest,
                    ranges,
                    meshlets: rebased(&mesh.meshlets, page_base).collect(),
                    sources,
                    parents: ResidentSet::parents_of(mesh.page_count as usize, &mesh.meshlets)
                        .into_iter()
                        .map(|list| list.into_iter().map(|p| p + page_base).collect())
                        .collect(),
                    root_pages: mesh.root_pages,
                    cut,
                    small: None,
                }
            }
        };
        self.new_meshes.push(new);
        if self.mesh_records.len() <= slot as usize {
            self.mesh_records.resize(slot as usize + 1, None);
        }
        self.mesh_records[slot as usize] = Some((record, sections));
        if self.pinned_bytes.len() <= slot as usize {
            self.pinned_bytes.resize(slot as usize + 1, 0);
        }
        self.pinned_bytes[slot as usize] = pinned_bytes;
        Ok(MeshId(slot))
    }

    /// The bytes mesh `mesh`, added by this editor, keeps resident in the page pool while it is
    /// in the scene: its root pages, or a small mesh's bytes in the page it shares (#387). 0 for
    /// a mesh of the build.
    pub fn mesh_pinned_bytes(&self, mesh: MeshId) -> u64 {
        self.pinned_bytes.get(mesh.0 as usize).copied().unwrap_or(0)
    }

    /// The entries taken of the rays' vertices and triangles tables, and the highest of each
    /// ever handed out: what a scene's [`DynamicCapacity`] must hold.
    pub fn ray_use(&self) -> [u32; 4] {
        let room = self.room.lock().expect("the room");
        [
            room.ray_vertices.taken(),
            room.ray_vertices.high,
            room.ray_triangles.taken(),
            room.ray_triangles.high,
        ]
    }

    /// The root pages the scene's pool can still pin, the pages its small meshes share (#387)
    /// and the bytes taken in them.
    pub fn page_room(&self) -> (u32, u32, u64) {
        let room = self.room.lock().expect("the room");
        let (pages, bytes) = room.shared_use();
        (room.root_room, pages, bytes)
    }

    /// Adds an instance of `mesh` standing at `position` in the world, turned by `rotation` and
    /// scaled by `scale`, in `material` ([`MeshletSceneBuilder::add_instance_at`]). Returns its
    /// slot.
    pub fn add_instance_at(
        &mut self,
        mesh: MeshId,
        position: CellPos,
        rotation: Quat,
        scale: f32,
        material: MaterialId,
    ) -> Result<u32> {
        self.add_instance_stretched(mesh, position, rotation, Vec3::splat(scale), material)
    }

    /// Adds an instance of `mesh` standing at `position`, turned by `rotation` and scaled by
    /// `scale` along each of its axes, in `material` ([`MeshletSceneBuilder::add_instance_scaled`]).
    /// Returns its slot.
    pub fn add_instance_stretched(
        &mut self,
        mesh: MeshId,
        position: CellPos,
        rotation: Quat,
        scale: Vec3,
        material: MaterialId,
    ) -> Result<u32> {
        let (scale, stretch) = super::split_scale(scale);
        let Some((info, sections)) = self.mesh_records.get(mesh.0 as usize).copied().flatten()
        else {
            return Err(GpuError::Unsupported(format!(
                "mesh {} is not in the scene",
                mesh.0
            )));
        };
        if material.0 + sections >= self.material_count {
            return Err(GpuError::Unsupported(format!(
                "material {} and {sections} section rows after it, of {} rows",
                material.0, self.material_count
            )));
        }
        let Some(slot) = self.room.lock().expect("the room").instances.take(1) else {
            return no_room("instances");
        };
        let position = position.normalized();
        let center =
            rotation * (Vec3::from(info.center) * scale * Vec3::from(stretch)) + position.local;
        // Slots past the table's end are handed out in order, so none is skipped; were one, its
        // record would be written vacant, as the culls and the structure read every slot.
        for gap in self.instances.len() as u32..slot {
            self.removed_instances.push(gap);
        }
        let record = GpuInstance {
            cell: position.cell.to_array(),
            mesh: mesh.0,
            local: position.local.to_array(),
            scale,
            rotation: rotation.to_array(),
            center: center.to_array(),
            radius: info.radius * scale,
            id: slot,
            material: material.0,
            flags: 0,
            texture: 0,
            stretch,
            channels: 0,
        };
        if self.instances.len() <= slot as usize {
            self.instances.resize(slot as usize + 1, vacant());
        }
        self.instances[slot as usize] = record;
        self.added.push(slot);
        Ok(slot)
    }

    /// Gives instance `instance` a texture of its own, by its sampled index
    /// ([`MeshletSceneBuilder::set_instance_texture`]).
    ///
    /// # Panics
    ///
    /// When `instance` is a mover's ([`MeshletSceneBuilder::reserve_movers`]).
    pub fn set_instance_texture(&mut self, instance: u32, sampled: u32) {
        self.assert_not_mover(instance);
        self.instances[instance as usize].texture = sampled + 1;
        self.modified.push(instance);
    }

    /// Has instance `instance`, just added in this edit, dissolve in and out by the camera's
    /// distance (D-106): it comes across `comes` and goes across `goes`, a side left `None` not
    /// fading. Each pixel is kept or not by the frame's noise against the crossing, the same noise
    /// for every instance, so a stand-in going across the crossing its pieces come across is
    /// replaced pixel by pixel, with no hole and no double (D-075's dithered crossing). The rays
    /// are not dithered: they meet the instance while it is in the scene. On a mesh with a ladder
    /// the ladder has the crossing and this does nothing.
    ///
    /// # Panics
    ///
    /// When `instance` is a mover's, or the scene has no table for fades
    /// ([`MeshletSceneBuilder::reserve_instance_fades`]).
    pub fn set_instance_fade(
        &mut self,
        instance: u32,
        comes: Option<InstanceFadeEdge>,
        goes: Option<InstanceFadeEdge>,
    ) {
        self.assert_not_mover(instance);
        assert!(
            self.fades.is_some(),
            "a scene without MeshletSceneBuilder::reserve_instance_fades"
        );
        let record = &mut self.instances[instance as usize];
        let centre = CellPos {
            cell: IVec3::from(record.cell),
            local: Vec3::from(record.center),
        };
        let side = |edge: Option<InstanceFadeEdge>| {
            edge.map_or(([0.0; 4], 0.0), |e| match e.centre {
                Some(point) => {
                    let to = point.relative_to(centre);
                    ([to.x, to.y, to.z, e.distance.max(1e-3)], e.band.max(1e-3))
                }
                None => ([0.0, 0.0, 0.0, e.distance.max(1e-3)], -e.band.max(1e-3)),
            })
        };
        let going = goes.is_some();
        let (comes, comes_band) = side(comes);
        let (goes, goes_band) = side(goes);
        record.flags |= INSTANCE_FADES;
        if going {
            record.flags |= INSTANCE_GOES;
        }
        self.pending_fades.push((
            instance,
            GpuInstanceFade {
                comes,
                goes,
                comes_band,
                goes_band,
                pad: [0.0; 2],
            },
        ));
        self.modified.push(instance);
    }

    /// Sets what sees instance `instance` ([`MeshletSceneBuilder::set_instance_visibility`],
    /// #301): one added in this edit, or one in the scene already (#338: a door's leaf hidden),
    /// from the frame the edit is published.
    ///
    /// # Panics
    ///
    /// When `instance` is a mover's.
    pub fn set_instance_visibility(&mut self, instance: u32, visibility: Visibility) {
        self.assert_not_mover(instance);
        let record = &mut self.instances[instance as usize];
        record.flags = (record.flags & !INSTANCE_VISIBILITY) | visibility.flags();
        self.modified.push(instance);
    }

    /// Places instance `instance` anew (#338: a door's leaf opened or shut at rest), from the
    /// frame the edit is published: at `position` in the world, turned by `rotation`, scaled by
    /// `scale`, as [`Self::add_instance_at`] places one. Its pixels get no motion of their own
    /// for the move (a mover's do), and the probes about it are not woken.
    ///
    /// # Panics
    ///
    /// When `instance` is a mover's, or vacant.
    pub fn set_instance_transform(
        &mut self,
        instance: u32,
        position: CellPos,
        rotation: Quat,
        scale: f32,
    ) {
        self.assert_not_mover(instance);
        let record = self.instances[instance as usize];
        assert!(
            record.flags & INSTANCE_VACANT == 0,
            "instance {instance} is vacant"
        );
        let (info, _) =
            self.mesh_records[record.mesh as usize].expect("an instance's mesh in the scene");
        let position = position.normalized();
        let center = rotation * (Vec3::from(info.center) * scale * Vec3::from(record.stretch))
            + position.local;
        self.moved_from.push(super::record_bounds(&record));
        self.instances[instance as usize] = GpuInstance {
            cell: position.cell.to_array(),
            local: position.local.to_array(),
            scale,
            rotation: rotation.to_array(),
            center: center.to_array(),
            radius: info.radius * scale,
            ..record
        };
        self.modified.push(instance);
    }

    /// Has the scene keep `item` alive until instance `instance` leaves it.
    pub fn keep(&mut self, instance: u32, item: impl Any + Send) {
        self.kept.push((instance, Box::new(item)));
    }

    /// Promotes instance `instance` to a mover of the scene's pool while it moves (#338, the
    /// owner's "promote while animating, demote when still"): a door about to swing. From the
    /// frame the edit is published, its record is hidden (but from the probes' rays) and the
    /// mover shows it where it stood: never both, never neither ([`MeshletScene::mover_shown`]
    /// tells when). The frames give the mover its transforms ([`MeshletScene::set_movers_at`],
    /// after the frame's [`MeshletRenderer::begin_frame`]); one given before the edit is
    /// published is the pose it shows first. Returns the mover's instance, or `None` when the
    /// pool is empty: the caller then moves the instance itself (a door snapped to its end).
    ///
    /// # Panics
    ///
    /// When the scene has no pool ([`MeshletSceneBuilder::reserve_mover_pool`]), or `instance`
    /// is a mover's, vacant or promoted already.
    pub fn promote(&mut self, instance: u32) -> Option<u32> {
        self.assert_not_mover(instance);
        let record = self.instances[instance as usize];
        assert!(
            record.flags & INSTANCE_VACANT == 0,
            "instance {instance} is vacant"
        );
        assert!(
            !self.promoted.values().any(|&(i, _)| i == instance),
            "instance {instance} is promoted already"
        );
        let mover = self
            .pool
            .as_ref()
            .expect("a scene with a pool of movers")
            .lock()
            .expect("the pool")
            .pop()?;
        let visibility = record.flags & INSTANCE_VISIBILITY;
        let (info, _) =
            self.mesh_records[record.mesh as usize].expect("an instance's mesh in the scene");
        let cell = CellPos {
            cell: IVec3::from_array(record.cell),
            local: Vec3::from_array(record.local),
        };
        self.promotions.push(Promotion {
            mover,
            instance,
            template: GpuInstance {
                flags: visibility,
                ..record
            },
            bounds: Vec3::from(info.center).extend(info.radius),
            at: MoverTransform {
                position: cell.relative_to(self.origin),
                rotation: Quat::from_array(record.rotation),
                scale: record.scale,
            },
        });
        self.promoted.insert(mover, (instance, visibility));
        // Hidden but from the probes' rays (`promoted_visibility`).
        let record = &mut self.instances[instance as usize];
        record.flags = (record.flags & !INSTANCE_VISIBILITY) | promoted_visibility(visibility);
        self.modified.push(instance);
        Some(mover)
    }

    /// Demotes the pool's mover `mover` ([`Self::promote`]) once its instance stands still: from
    /// the frame the edit is published, the instance's record stands at `position`, turned by
    /// `rotation` and scaled by `scale` (the mover's last pose) with its visibility back, and
    /// the mover is hidden. The mover returns to the pool `FRAMES_IN_FLIGHT + 1` frames later.
    ///
    /// # Panics
    ///
    /// When `mover` is not one this editor promoted.
    pub fn demote(&mut self, mover: u32, position: CellPos, rotation: Quat, scale: f32) {
        let (instance, visibility) = self
            .promoted
            .remove(&mover)
            .expect("a mover this editor promoted");
        self.set_instance_transform(instance, position, rotation, scale);
        let record = &mut self.instances[instance as usize];
        record.flags = (record.flags & !INSTANCE_VISIBILITY) | visibility;
        self.demotions.push(mover);
    }

    /// Removes instance `instance`: its slot is vacant from the frame the edit is published.
    ///
    /// # Panics
    ///
    /// When `instance` is a mover's: the frames write it every frame; or promoted: demote it
    /// first.
    pub fn remove_instance(&mut self, instance: u32) {
        self.assert_not_mover(instance);
        assert!(
            !self.promoted.values().any(|&(i, _)| i == instance),
            "instance {instance} is promoted: demote it first"
        );
        self.instances[instance as usize].flags = INSTANCE_VACANT;
        self.removed_instances.push(instance);
    }

    /// Removes mesh `mesh`, whose instances are removed in the same edit or before.
    ///
    /// # Panics
    ///
    /// When a mover shows `mesh` or it is skinned: the movers' structure reads its structure,
    /// and the skin pass writes its pinned pages, every frame.
    pub fn remove_mesh(&mut self, mesh: MeshId) {
        assert!(
            !self.held.get(mesh.0 as usize).copied().unwrap_or(false),
            "mesh {} is a mover's or skinned: a dynamic scene keeps it",
            mesh.0
        );
        assert!(
            !self
                .promoted
                .values()
                .any(|&(i, _)| self.instances[i as usize].mesh == mesh.0),
            "mesh {} shows a promoted instance: demote it first",
            mesh.0
        );
        self.mesh_records[mesh.0 as usize] = None;
        if let Some(bytes) = self.pinned_bytes.get_mut(mesh.0 as usize) {
            *bytes = 0;
        }
        self.removed_meshes.push(mesh.0);
    }

    /// Marks the edit in progress: what it adds from here on can be given back
    /// ([`Self::give_back`]).
    pub fn mark(&self) -> EditMark {
        EditMark {
            edit: self.edits,
            meshes: self.new_meshes.len(),
            instances: self.added.len(),
        }
    }

    /// Takes out what the edit in progress added since `mark` and still holds: the instances,
    /// then the meshes, as [`Self::remove_instance`] and [`Self::remove_mesh`] do, an instance
    /// promoted since demoted where it stands first. For a load that failed part way (#404): what
    /// it had added would be published with no one left to take it out, its room and its pinned
    /// roots lost until the scene is built anew. They are published and leave by the same edit, on
    /// no frame shown, and their room comes back as any removed mesh's does, `FRAMES_IN_FLIGHT + 1`
    /// frames later. Returns how many instances and meshes it took out: none for a mark of an
    /// edit since finished.
    pub fn give_back(&mut self, mark: EditMark) -> (usize, usize) {
        if mark.edit != self.edits {
            return (0, 0);
        }
        let instances: Vec<u32> = self
            .added
            .iter()
            .skip(mark.instances)
            .copied()
            .filter(|&i| self.instances[i as usize].flags & INSTANCE_VACANT == 0)
            .collect();
        for &instance in &instances {
            let mover = self
                .promoted
                .iter()
                .find(|&(_, &(i, _))| i == instance)
                .map(|(&mover, _)| mover);
            if let Some(mover) = mover {
                let record = self.instances[instance as usize];
                self.demote(
                    mover,
                    CellPos {
                        cell: IVec3::from_array(record.cell),
                        local: Vec3::from_array(record.local),
                    },
                    Quat::from_array(record.rotation),
                    record.scale,
                );
            }
            self.remove_instance(instance);
        }
        let meshes: Vec<u32> = self
            .new_meshes
            .iter()
            .skip(mark.meshes)
            .map(|m| m.slot)
            .filter(|&slot| self.mesh_records[slot as usize].is_some())
            .collect();
        for &mesh in &meshes {
            self.remove_mesh(MeshId(mesh));
        }
        (instances.len(), meshes.len())
    }

    /// Panics when `instance` is a mover's slot.
    fn assert_not_mover(&self, instance: u32) {
        assert!(
            !self.movers.contains(&instance),
            "instance {instance} is a mover's: the frames write it, not the editor"
        );
    }

    /// Finishes the edit: the new meshes' tables written and their structures built, their root
    /// pages and the pages `view` wants of them read, the next top-level structure built. The
    /// frames take it in with [`MeshletScene::apply`].
    pub fn finish(&mut self, view: Option<&StartView>) -> Result<SceneEdit> {
        let device = Arc::clone(&self.device);
        // The marks of this edit are of an edit gone ([`Self::give_back`]).
        self.edits += 1;
        let new_meshes = std::mem::take(&mut self.new_meshes);
        // Their structures, in one submission.
        let mut blases: Vec<Option<AccelerationStructure>> = Vec::new();
        if self.rays.is_some() && !new_meshes.is_empty() {
            let triangles: Vec<BlasTriangles<'_>> = new_meshes
                .iter()
                .map(|m| {
                    let cut = m.cut.as_ref().expect("a cut with rays");
                    BlasTriangles {
                        positions: &cut.positions,
                        indices: &cut.indices,
                        opaque: cut.opaque,
                        opacity: None,
                    }
                })
                .collect();
            blases.extend(
                device
                    .build_blases(&triangles, "mesh BLAS")?
                    .into_iter()
                    .map(Some),
            );
        }
        blases.resize_with(new_meshes.len(), || None);
        // Their tables, where no frame reads.
        let meshlet_size = std::mem::size_of::<GpuMeshlet>() as u64;
        let mesh_size = std::mem::size_of::<GpuMesh>() as u64;
        let mut writes: Vec<(&Buffer, u64, Cow<'_, [u8]>)> = Vec::new();
        for (m, blas) in new_meshes.iter().zip(&blases) {
            writes.push((
                &*self.meshlets,
                u64::from(m.ranges.meshlets.0) * meshlet_size,
                Cow::Borrowed(bytemuck::cast_slice(&m.meshlets)),
            ));
            writes.push((
                &*self.meshes,
                u64::from(m.slot) * mesh_size,
                Cow::Borrowed(bytemuck::bytes_of(&m.record)),
            ));
            if let (Some(tables), Some(cut), Some(blas)) = (&self.rays, &m.cut, blas) {
                writes.extend(raytrace::cut_writes(
                    tables,
                    m.slot,
                    cut,
                    m.ranges.ray_vertices.0,
                    m.ranges.ray_triangles.0,
                    blas.address(),
                ));
            }
        }
        let list: Vec<(&Buffer, u64, &[u8])> = writes
            .iter()
            .map(|(b, at, bytes)| (*b, *at, bytes.as_ref()))
            .collect();
        device.write_buffers_staged(&list)?;

        // The pages: each mesh's roots, then those its first view wants.
        let mut pages = PageEdit::default();
        // Read roots first, then the first view's pages: the staging holds them in that order.
        let mut read_roots: Vec<&PageSource> = Vec::new();
        let mut read_preload: Vec<&PageSource> = Vec::new();
        let mut preload: Vec<(u32, f32)> = Vec::new();
        for m in &new_meshes {
            // A small mesh has no page of its own: its bytes go after the pages.
            if m.small.is_some() {
                continue;
            }
            let first = m.ranges.pages.0;
            for p in 0..m.root_pages {
                pages.roots.push((first + p, 0));
                read_roots.push(&m.sources[p as usize]);
            }
            if let Some(view) = view {
                let instances: Vec<&GpuInstance> = self
                    .added
                    .iter()
                    .map(|&i| &self.instances[i as usize])
                    .filter(|i| i.mesh == m.slot)
                    .collect();
                let mut need = vec![0.0_f32; m.ranges.pages.1 as usize];
                mesh_start_needs(view, &m.record, &m.meshlets, &instances, |page, px| {
                    let p = (page - first) as usize;
                    need[p] = need[p].max(px);
                });
                let local: Vec<Vec<u32>> = m
                    .parents
                    .iter()
                    .map(|list| list.iter().map(|&p| p - first).collect())
                    .collect();
                for (p, n) in preload_order(&need, &local, m.root_pages) {
                    preload.push((first + p, n));
                    read_preload.push(&m.sources[p as usize]);
                }
            }
        }
        let mut bytes = read_sources(read_roots.into_iter().chain(read_preload), &[])?;
        // The small meshes' bytes, each for its shared page (#387), which comes with them until
        // an edit bringing it is finished.
        for m in &new_meshes {
            if let (Some(small), Some((page, at, _))) = (&m.small, m.ranges.shared) {
                let sent = {
                    let room = self.room.lock().expect("the room");
                    room.shared.iter().any(|s| s.page == page && s.sent)
                };
                if !sent && !pages.shared.contains(&page) {
                    pages.shared.push(page);
                }
                pages
                    .writes
                    .push((page, at, bytes.len() as u64, small.len() as u32));
                bytes.extend_from_slice(small);
            }
        }
        let roots = pages.roots.len();
        for (k, root) in pages.roots.iter_mut().enumerate() {
            root.1 = (k * PAGE_SIZE) as u64;
        }
        pages.preload = preload
            .iter()
            .enumerate()
            .map(|(k, &(page, need))| (page, need, ((roots + k) * PAGE_SIZE) as u64))
            .collect();
        // The instances' records, after the pages; then room for the page-table entries.
        let instance_size = std::mem::size_of::<GpuInstance>() as u64;
        // The slots added, removed, or changed in place (#338: moved, hidden, retextured).
        let modified = std::mem::take(&mut self.modified);
        let mut changed: Vec<u32> = self
            .added
            .iter()
            .chain(&self.removed_instances)
            .chain(&modified)
            .copied()
            .collect();
        changed.sort_unstable();
        changed.dedup();
        let mut ring_changes = std::mem::take(&mut self.moved_from);
        ring_changes.extend(
            changed
                .iter()
                .filter_map(|&slot| self.instances.get(slot as usize))
                .map(super::record_bounds)
                .filter(|&(_, radius)| radius > 0.0),
        );
        let records_at = bytes.len() as u64;
        let table_at = records_at + changed.len() as u64 * instance_size;
        let new_pages: u64 = new_meshes.iter().map(|m| u64::from(m.ranges.pages.1)).sum();
        // An entry per new page, and one per page evicted for those loaded.
        let entries = new_pages + (roots + preload.len() + 2 * pages.shared.len()) as u64;
        // The fades this edit sets, into slots no frame reads.
        if let Some(fades) = &self.fades {
            let size = std::mem::size_of::<GpuInstanceFade>() as u64;
            let writes: Vec<(&Buffer, u64, &[u8])> = self
                .pending_fades
                .iter()
                .map(|(slot, fade)| {
                    (
                        fades.as_ref(),
                        u64::from(*slot) * size,
                        bytemuck::bytes_of(fade),
                    )
                })
                .collect();
            device.write_buffers_staged(&writes)?;
        }
        self.pending_fades.clear();
        let staging = device.create_buffer(BufferDesc {
            size: (table_at + entries * 4).max(4),
            usage: vk::BufferUsageFlags::TRANSFER_SRC,
            location: MemoryLocation::CpuToGpu,
            category: MemoryCategory::Transfer,
            name: "scene edit staging",
        })?;
        staging.write(0, &bytes);
        let mut instance_copies = Vec::with_capacity(changed.len());
        for (k, &slot) in changed.iter().enumerate() {
            let at = records_at + k as u64 * instance_size;
            staging.write(at, std::slice::from_ref(&self.instances[slot as usize]));
            instance_copies.push((at, u64::from(slot) * instance_size, instance_size));
        }
        // The top-level structure over every slot up to the highest, vacant ones masked out.
        let instance_high = self.instances.len() as u32;
        let tlas = match &self.tlas {
            Some(t) => {
                let instance_writes: Vec<(&Buffer, u64, &[u8])> = changed
                    .iter()
                    .map(|&slot| {
                        (
                            &t.instances,
                            u64::from(slot) * instance_size,
                            bytemuck::bytes_of(&self.instances[slot as usize]),
                        )
                    })
                    .collect();
                device.write_buffers_staged(&instance_writes)?;
                let tables = self.rays.as_ref().expect("rays with a structure");
                let push = raytrace::tlas_push(
                    t.instances.address(),
                    tables,
                    t.records.address(),
                    instance_high,
                    self.origin,
                );
                device.execute_compute_once_on(QueueKind::Compute, |commands| {
                    commands.bind_pipeline(&t.pipeline);
                    commands.push_constants(&t.pipeline, &push);
                    commands.dispatch(instance_high.div_ceil(64), 1, 1);
                })?;
                Some(device.build_tlas(t.records.address(), instance_high, "scene TLAS")?)
            }
            None => None,
        };
        pages.meshes = Vec::with_capacity(new_meshes.len());
        let mut meshes = Vec::with_capacity(new_meshes.len());
        for (m, blas) in new_meshes.into_iter().zip(blases) {
            pages.meshes.push((m.ranges.pages.0, m.sources, m.parents));
            let triangles = m.cut.as_ref().map_or(0, |c| c.indices.len() as u64 / 3);
            meshes.push(AddedMesh {
                slot: m.slot,
                mesh: LiveMesh {
                    record: m.record,
                    finest: m.finest,
                    ranges: m.ranges,
                },
                blas: blas.map(|b| (b, triangles)),
            });
        }
        let mut kept = std::mem::take(&mut self.kept);
        let added = std::mem::take(&mut self.added)
            .into_iter()
            .map(|slot| {
                let mut live = LiveInstance {
                    mesh: self.instances[slot as usize].mesh,
                    kept: Vec::new(),
                };
                let mut k = 0;
                while k < kept.len() {
                    if kept[k].0 == slot {
                        live.kept.push(kept.swap_remove(k).1);
                    } else {
                        k += 1;
                    }
                }
                (slot, live)
            })
            .collect();
        // Nothing fails from here on: the shared pages this edit brings are on their way.
        let page_high = {
            let mut room = self.room.lock().expect("the room");
            for s in &mut room.shared {
                s.sent |= pages.shared.contains(&s.page);
            }
            room.pages.high
        };
        Ok(SceneEdit {
            staging,
            preloaded: preload.len() as u32,
            pages,
            table_at,
            instance_copies,
            tlas,
            instance_high,
            page_high,
            meshes,
            added,
            removed_instances: std::mem::take(&mut self.removed_instances),
            removed_meshes: std::mem::take(&mut self.removed_meshes),
            promotions: std::mem::take(&mut self.promotions),
            demotions: std::mem::take(&mut self.demotions),
            ring_changes,
        })
    }
}

/// A vacant slot's record.
fn vacant() -> GpuInstance {
    GpuInstance {
        flags: INSTANCE_VACANT,
        stretch: [1.0; 3],
        ..GpuInstance::zeroed()
    }
}

/// The pages of one mesh its first view wants (`need`, per page of the mesh, numbered from 0),
/// with every page holding a parent of their clusters: the neediest first, the shallower among
/// equals, a page after all its parents (its first `roots` pages, its roots, pinned already).
fn preload_order(need: &[f32], parents: &[Vec<u32>], roots: u32) -> Vec<(u32, f32)> {
    let mut need = need.to_vec();
    let mut lend: Vec<u32> = (0..need.len() as u32)
        .filter(|&p| need[p as usize] > 0.0)
        .collect();
    while let Some(page) = lend.pop() {
        let value = need[page as usize];
        for &parent in &parents[page as usize] {
            if need[parent as usize] < value {
                need[parent as usize] = value;
                lend.push(parent);
            }
        }
    }
    let depth = streaming::page_depths(parents);
    let mut taken: Vec<bool> = (0..need.len() as u32).map(|p| p < roots).collect();
    let mut wanted: Vec<u32> = (0..need.len() as u32)
        .filter(|&p| need[p as usize] > 0.0 && !taken[p as usize])
        .collect();
    wanted.sort_by(|&a, &b| {
        let (a, b) = (a as usize, b as usize);
        need[b]
            .total_cmp(&need[a])
            .then(depth[a].cmp(&depth[b]))
            .then(a.cmp(&b))
    });
    let mut order = Vec::new();
    for page in wanted {
        if parents[page as usize].iter().all(|&p| taken[p as usize]) {
            taken[page as usize] = true;
            order.push((page, need[page as usize]));
        }
    }
    order
}

impl MeshletScene {
    /// The worker's side of this scene (#220, [`SceneEditor`]), once: a scene built with
    /// [`MeshletSceneBuilder::reserve_dynamic`] has one; `None` for others, or after the first
    /// call.
    pub fn editor(
        &mut self,
        device: &Arc<Device>,
        shaders: &ShaderCompiler,
    ) -> Result<Option<SceneEditor>> {
        let Some(dynamic) = self.dynamic.as_mut() else {
            return Ok(None);
        };
        let Some(EditorSeed {
            instances,
            meshes: mesh_records,
            movers,
            held,
        }) = dynamic.seed.take()
        else {
            return Ok(None);
        };
        let capacity = dynamic.capacity.instances;
        let rays = self.rays.as_ref().and_then(SceneRays::tables);
        let tlas = match &rays {
            Some(_) => {
                let module = device.create_shader_module(
                    &shaders.compile(
                        "meshlet.slang",
                        "tlas_instances_main",
                        ShaderStage::Compute,
                    )?,
                    "edit TLAS instances",
                )?;
                let pipeline = device.create_compute_pipeline(&ComputePipelineDesc {
                    shader: (module, "tlas_instances_main"),
                    push_constant_bytes: raytrace::TLAS_PUSH_BYTES,
                    name: "edit TLAS instances",
                });
                device.destroy_shader_module(module);
                let instance_table = device.create_buffer(BufferDesc {
                    size: u64::from(capacity.max(1)) * std::mem::size_of::<GpuInstance>() as u64,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER
                        | vk::BufferUsageFlags::TRANSFER_DST,
                    location: MemoryLocation::GpuOnly,
                    category: MemoryCategory::Geometry,
                    name: "edit TLAS instance table",
                })?;
                device.write_buffer_staged(&instance_table, 0, bytemuck::cast_slice(&instances))?;
                Some(EditorTlas {
                    instances: instance_table,
                    records: device.create_buffer(BufferDesc {
                        size: u64::from(capacity.max(1)) * 64,
                        usage: vk::BufferUsageFlags::STORAGE_BUFFER
                            | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR,
                        location: MemoryLocation::GpuOnly,
                        category: MemoryCategory::Transfer,
                        name: "edit TLAS instance records",
                    })?,
                    pipeline: pipeline?,
                })
            }
            None => None,
        };
        if dynamic.fades_wanted {
            dynamic.fades = Some(Arc::new(device.create_buffer(BufferDesc {
                size: u64::from(capacity.max(1)) * std::mem::size_of::<GpuInstanceFade>() as u64,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
                location: MemoryLocation::GpuOnly,
                category: MemoryCategory::Geometry,
                name: "instance fades",
            })?));
        }
        Ok(Some(SceneEditor {
            device: Arc::clone(device),
            fades: dynamic.fades.clone(),
            pending_fades: Vec::new(),
            room: Arc::clone(&dynamic.room),
            meshlets: Arc::clone(&self.meshlets),
            meshes: Arc::clone(&self.meshes),
            rays,
            tlas,
            origin: self.origin,
            material_count: self.material_count,
            instances,
            mesh_records,
            pinned_bytes: Vec::new(),
            pack: !std::env::var("FORGE_NO_PAGE_PACKING").is_ok_and(|v| v != "0"),
            movers,
            held,
            edits: 0,
            new_meshes: Vec::new(),
            modified: Vec::new(),
            moved_from: Vec::new(),
            added: Vec::new(),
            kept: Vec::new(),
            removed_instances: Vec::new(),
            removed_meshes: Vec::new(),
            pool: self
                .movers
                .as_ref()
                .and_then(|m| m.pool.as_ref())
                .map(|p| Arc::clone(&p.borrow().free)),
            promoted: HashMap::new(),
            promotions: Vec::new(),
            demotions: Vec::new(),
        }))
    }

    /// Takes in an edit its editor finished (#220): its pages join the residency now, and the
    /// next frame begun ([`MeshletRenderer::begin_frame`]) publishes it: its copies, its
    /// instances and its top-level structure. Fails, changing nothing, when the pool cannot
    /// hold the new meshes' roots, which [`SceneEditor::add_mesh`] prevents by refusing a mesh
    /// whose roots don't fit: if it ever fails the editor's view of the scene is wrong, and the
    /// scene should be built anew.
    pub fn apply(&mut self, edit: SceneEdit) -> Result<()> {
        let (Some(dynamic), Some(streamer)) = (self.dynamic.as_mut(), self.streamer.as_mut())
        else {
            return Err(GpuError::Unsupported(
                "an edit of a scene built whole".into(),
            ));
        };
        let plan = streamer
            .apply(edit.pages, dynamic.frame + 1)
            .map_err(GpuError::Unsupported)?;
        // The page-table entries, in runs of consecutive pages.
        let mut table = Vec::new();
        let mut at = edit.table_at;
        let mut k = 0;
        while k < plan.table.len() {
            let mut end = k + 1;
            while end < plan.table.len() && plan.table[end].0 == plan.table[end - 1].0 + 1 {
                end += 1;
            }
            let values: Vec<u32> = plan.table[k..end].iter().map(|&(_, v)| v).collect();
            edit.staging.write(at, &values);
            let bytes = 4 * values.len() as u64;
            table.push((at, u64::from(plan.table[k].0) * 4, bytes));
            at += bytes;
            k = end;
        }
        debug_assert!(at <= edit.staging.size());
        dynamic.staged.push(Applied {
            staging: edit.staging,
            pool: plan.pages,
            table,
            instances: edit.instance_copies,
            tlas: edit.tlas,
            instance_high: edit.instance_high,
            page_high: edit.page_high,
            meshes: edit.meshes,
            added: edit.added,
            removed_instances: edit.removed_instances,
            removed_meshes: edit.removed_meshes,
            promotions: edit.promotions,
            demotions: edit.demotions,
            ring_changes: edit.ring_changes,
        });
        Ok(())
    }

    /// The start of frame `frame` for a dynamic scene: the edits applied since the last frame
    /// are published, and what left `FRAMES_IN_FLIGHT + 1` frames ago is freed.
    pub(super) fn begin_dynamic_frame(&mut self, frame: u64) {
        let Some(dynamic) = self.dynamic.as_mut() else {
            return;
        };
        dynamic.frame = frame;
        // Last frame's copies have been recorded: their staging leaves with that frame.
        for applied in std::mem::take(&mut dynamic.this_frame) {
            dynamic.leaving.push((
                frame + FRAMES_IN_FLIGHT as u64,
                Leaving::Item(Box::new(applied.staging)),
            ));
        }
        let gone = frame + FRAMES_IN_FLIGHT as u64 + 1;
        // The instances' counts: triangles, finest clusters, work bound, clusters.
        let mut counts = [0_i64; 4];
        let mut count = |mesh: &LiveMesh, sign: i64| {
            for (c, v) in counts.iter_mut().zip(instance_counts(mesh)) {
                *c += sign * v;
            }
        };
        for mut applied in std::mem::take(&mut dynamic.staged) {
            dynamic
                .ring_changes
                .get_mut()
                .append(&mut applied.ring_changes);
            self.instance_count = self.instance_count.max(applied.instance_high);
            self.page_count = self.page_count.max(applied.page_high);
            for AddedMesh { slot, mesh, blas } in std::mem::take(&mut applied.meshes) {
                if let (Some(rays), Some((blas, triangles))) = (self.rays.as_mut(), blas) {
                    rays.set_blas(slot, blas, triangles);
                }
                if dynamic.meshes.len() <= slot as usize {
                    dynamic.meshes.resize_with(slot as usize + 1, || None);
                }
                dynamic.meshes[slot as usize] = Some(mesh);
            }
            for (slot, instance) in std::mem::take(&mut applied.added) {
                let mesh = dynamic.meshes[instance.mesh as usize]
                    .as_ref()
                    .expect("an instance's mesh is in the scene");
                count(mesh, 1);
                if dynamic.instances.len() <= slot as usize {
                    dynamic.instances.resize_with(slot as usize + 1, || None);
                }
                dynamic.instances[slot as usize] = Some(instance);
            }
            for slot in std::mem::take(&mut applied.removed_instances) {
                if let Some(instance) = dynamic
                    .instances
                    .get_mut(slot as usize)
                    .and_then(Option::take)
                {
                    if let Some(mesh) = dynamic.meshes[instance.mesh as usize].as_ref() {
                        count(mesh, -1);
                    }
                    dynamic
                        .leaving
                        .push((gone, Leaving::Instance(slot, instance)));
                }
            }
            for slot in std::mem::take(&mut applied.removed_meshes) {
                if let Some(mesh) = dynamic.meshes.get_mut(slot as usize).and_then(Option::take) {
                    dynamic
                        .leaving
                        .push((gone, Leaving::Mesh(slot, Box::new(mesh))));
                }
            }
            // The pool's promotions and demotions (#338), on the frame the edit hides their
            // instances' records or puts them back.
            if let Some(movers) = &self.movers {
                for p in std::mem::take(&mut applied.promotions) {
                    let k = (p.mover - movers.first) as usize;
                    movers.show(k, p.instance, p.template, p.bounds, p.at);
                }
                for mover in std::mem::take(&mut applied.demotions) {
                    movers.hide((mover - movers.first) as usize, gone);
                }
            }
            if let (Some(rays), Some(tlas)) = (self.rays.as_mut(), applied.tlas.take())
                && let Some(old) = rays.replace_tlas(tlas)
            {
                dynamic.leaving.push((
                    frame + FRAMES_IN_FLIGHT as u64,
                    Leaving::Item(Box::new(old)),
                ));
            }
            dynamic.this_frame.push(applied);
        }
        let add = |total: &mut u64, delta: i64| *total = total.saturating_add_signed(delta);
        add(&mut self.total_triangles, counts[0]);
        add(&mut self.finest_clusters, counts[1]);
        add(&mut self.work_bound, counts[2]);
        add(&mut self.instance_meshlets, counts[3]);
        self.max_meshlets = dynamic
            .meshes
            .iter()
            .flatten()
            .map(|m| m.record.meshlet_count)
            .max()
            .unwrap_or(0);
        // What no frame reads any more.
        let mut k = 0;
        while k < dynamic.leaving.len() {
            if dynamic.leaving[k].0 > frame {
                k += 1;
                continue;
            }
            match dynamic.leaving.swap_remove(k).1 {
                Leaving::Instance(slot, instance) => {
                    drop(instance);
                    dynamic
                        .room
                        .lock()
                        .expect("the room")
                        .instances
                        .give(slot, 1);
                }
                Leaving::Mesh(slot, mesh) => {
                    let (first, count) = mesh.ranges.pages;
                    if let Some(streamer) = self.streamer.as_mut() {
                        streamer.release(first..first + count);
                    }
                    if let Some(rays) = self.rays.as_mut() {
                        drop(rays.take_blas(slot));
                    }
                    let emptied = dynamic
                        .room
                        .lock()
                        .expect("the room")
                        .give_mesh(slot, &mesh.ranges);
                    // The shared page a small mesh was the last of (#387). Its number may be
                    // taken again at once: the edit that brings it back is applied after this.
                    if let (Some(page), Some(streamer)) = (emptied, self.streamer.as_mut()) {
                        streamer.release(page..page + 1);
                    }
                }
                Leaving::Item(item) => drop(item),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_taken_first_fit_and_given_back_whole() {
        let mut r = Ranges::new(10, 2);
        assert_eq!(r.take(3), Some(2));
        assert_eq!(r.take(3), Some(5));
        assert_eq!(r.take(3), None, "two entries left");
        assert_eq!(r.high, 8);
        // Given back between two taken ranges, then beside the free end: one range again.
        r.give(2, 3);
        assert_eq!(r.free, vec![(2, 3), (8, 2)]);
        assert_eq!(r.take(2), Some(2), "the first that fits");
        r.give(5, 3);
        assert_eq!(r.free, vec![(4, 6)], "merged both ways");
        r.give(2, 2);
        r.give(0, 2);
        assert_eq!(r.free, vec![(0, 10)]);
        assert_eq!(r.take(0), Some(0), "nothing taken for nothing");
        assert_eq!(r.high, 8, "the highest entry ever handed out");
        assert_eq!(r.taken(), 0);
        assert_eq!(r.take(3), Some(0));
        assert_eq!(r.take(4), Some(3));
        r.give(0, 3);
        assert_eq!(
            (r.taken(), r.high),
            (4, 8),
            "the free end past the highest counts for nothing"
        );
    }

    #[test]
    fn a_mesh_that_does_not_fit_takes_nothing() {
        let mut room = Room {
            meshes: Ranges::new(4, 0),
            instances: Ranges::new(4, 0),
            meshlets: Ranges::new(100, 0),
            pages: Ranges::new(10, 0),
            ray_vertices: Ranges::new(100, 0),
            ray_triangles: Ranges::new(10, 0),
            root_room: 5,
            shared: Vec::new(),
        };
        let (slot, ranges) = room.take_mesh([40, 4, 30, 8], 3).unwrap();
        assert_eq!((slot, ranges.pages), (0, (0, 4)));
        assert_eq!(room.root_room, 2);
        // Too many triangles: the slot and the ranges taken before go back, no roots are taken.
        assert_eq!(
            room.take_mesh([40, 4, 30, 8], 1).unwrap_err(),
            "rays' triangles"
        );
        assert_eq!(room.meshes.free, vec![(1, 3)]);
        assert_eq!(room.pages.free, vec![(4, 6)]);
        assert_eq!(room.root_room, 2);
        // Too many roots: refused before anything is taken.
        assert_eq!(room.take_mesh([1, 1, 0, 0], 3).unwrap_err(), "root pages");
        assert_eq!(room.meshes.free, vec![(1, 3)]);
        assert_eq!(room.give_mesh(slot, &ranges), None);
        assert_eq!(room.meshlets.free, vec![(0, 100)]);
        assert_eq!(room.root_room, 5);
    }

    #[test]
    fn small_meshes_share_pages_that_leave_with_their_last() {
        let mut room = Room {
            meshes: Ranges::new(8, 0),
            instances: Ranges::new(8, 0),
            meshlets: Ranges::new(100, 0),
            pages: Ranges::new(3, 0),
            ray_vertices: Ranges::new(100, 0),
            ray_triangles: Ranges::new(100, 0),
            root_room: 2,
            shared: Vec::new(),
        };
        let half = (PAGE_SIZE / 2) as u32;
        // The first opens a page: a page number and a root's room; the second fits beside it.
        assert_eq!(room.take_shared(half), Ok((0, 0, true)));
        assert_eq!(room.take_shared(half - 16), Ok((0, half, false)));
        assert_eq!((room.root_room, room.pages.free.clone()), (1, vec![(1, 2)]));
        // 16 bytes left there: the third opens another, the fourth takes the first's rest.
        assert_eq!(room.take_shared(32), Ok((1, 0, true)));
        assert_eq!(room.take_shared(16), Ok((0, 2 * half - 16, false)));
        assert_eq!(room.shared_use(), (2, u64::from(2 * half) + 32));
        // No root's room left: a mesh that fits no shared page is refused, nothing taken.
        assert!(room.shared_fits(half) && !room.shared_fits(2 * half));
        assert_eq!(room.take_shared(2 * half), Err("root pages"));
        assert_eq!(room.shared.len(), 2);
        // A page stays while a mesh is in it, and its freed bytes are taken again.
        assert_eq!(room.give_shared(0, 0, half), None);
        assert_eq!(room.take_shared(half - 32), Ok((0, 0, false)));
        assert_eq!(room.give_shared(0, 0, half - 32), None);
        assert_eq!(room.give_shared(0, half, half - 16), None);
        // Its last mesh gone, it is no longer shared: its number and its root's room are back.
        assert_eq!(room.give_shared(0, 2 * half - 16, 16), Some(0));
        assert_eq!(
            (room.root_room, room.pages.free.clone()),
            (1, vec![(0, 1), (2, 1)])
        );
        // A mesh's ranges give its bytes back with the rest.
        let (slot, mut ranges) = room.take_mesh([10, 0, 5, 5], 0).unwrap();
        ranges.shared = Some((1, 0, 32));
        assert_eq!(room.give_mesh(slot, &ranges), Some(1));
        assert_eq!((room.root_room, room.pages.free.clone()), (2, vec![(0, 3)]));
        assert!(room.shared.is_empty());
    }

    #[test]
    fn root_pages_keep_a_share_of_the_pool_for_the_rest() {
        assert_eq!(root_room(16384, 0), 15872);
        assert_eq!(root_room(16384, 100), 15772);
        // Built past the share: what the pool has left, as before the share.
        assert_eq!(root_room(1000, 980), 20);
        assert_eq!(root_room(800, 900), 0, "more pinned than the pool");
    }

    #[test]
    fn a_new_mesh_loads_its_wanted_pages_after_their_parents() {
        // Root 0 over 1 and 2; 3 under both.
        let parents = vec![vec![], vec![0], vec![0], vec![1, 2]];
        let need = [0.0, 0.0, 1.0, 3.0];
        // Page 3 lends its need to 1 and 2: 1 and 2 first (the shallower), then 3.
        assert_eq!(
            preload_order(&need, &parents, 1),
            vec![(1, 3.0), (2, 3.0), (3, 3.0)]
        );
        assert!(preload_order(&[0.0; 4], &parents, 1).is_empty());
    }

    /// A GPU test (`FORGE_GPU_TESTS=1`, #404): what an edit added since a mark is given back,
    /// what it added before stays, a mark gives back once and never after its edit; and the room
    /// is back once the frames that could have read it are done: the tables' entries, the root
    /// pages' room and the page a small mesh shared.
    #[test]
    fn what_an_edit_added_since_a_mark_is_given_back() {
        let Some(gpu) = forge_gpu::Headless::for_test(forge_gpu::headless::shaders_of(env!(
            "CARGO_MANIFEST_DIR"
        ))) else {
            return;
        };
        let rock = |seed, detail| {
            MeshletMesh::build(&forge_geom::procedural::asteroid(
                forge_core::Seed::new(seed),
                detail,
                1.0,
                0.3,
            ))
        };
        let (small, large) = (rock(7, 8), rock(9, 96));
        let mut builder = MeshletSceneBuilder::new();
        let base = builder.add_mesh(&small);
        builder.add_instance(base, Mat4::IDENTITY);
        builder.set_material_rows(vec![GpuMaterial::uv_test_row([0.0; 3])]);
        builder.set_ray_traced(false);
        builder.reserve_dynamic(DynamicCapacity {
            meshes: 8,
            instances: 16,
            meshlets: 4 * (small.meshlets.len() + large.meshlets.len()) as u32,
            pages: 4 * (small.page_count + large.page_count) + 4,
            ray_vertices: 0,
            ray_triangles: 0,
        });
        let mut scene = builder
            .build_with(
                &gpu.device,
                Residency::Streamed(crate::StreamingConfig::from_mib(64, 8)),
            )
            .unwrap();
        let mut editor = scene
            .editor(&gpu.device, &gpu.shaders)
            .unwrap()
            .expect("a dynamic scene's editor");
        let rays = MeshRays {
            budget: 0,
            error: 0.0,
            terrain: false,
        };
        // The entries taken of each table, the root pages' room and the shared pages.
        let room = |editor: &SceneEditor| {
            let room = editor.room.lock().unwrap();
            (
                [
                    room.meshes.taken(),
                    room.instances.taken(),
                    room.meshlets.taken(),
                    room.pages.taken(),
                ],
                room.root_room,
                room.shared.len(),
            )
        };
        let place = |editor: &mut SceneEditor, mesh, x: f64| {
            editor
                .add_instance_at(
                    mesh,
                    CellPos::from_f64(glam::DVec3::new(x, 0.0, 0.0)),
                    Quat::IDENTITY,
                    1.0,
                    MaterialId(0),
                )
                .unwrap()
        };
        // The instances the build left in the scene.
        let built = scene
            .dynamic
            .as_ref()
            .unwrap()
            .instances
            .iter()
            .flatten()
            .count();
        // Added before the mark: it stays.
        let kept = place(&mut editor, base, 2.0);
        let before = room(&editor);
        let mark = editor.mark();
        let a = editor.add_mesh(&small, rays).unwrap();
        let b = editor.add_mesh(&large, rays).unwrap();
        place(&mut editor, a, 4.0);
        place(&mut editor, b, 6.0);
        place(&mut editor, base, 8.0);
        // One its source took out itself: it is not taken out twice.
        let gone = place(&mut editor, a, 5.0);
        editor.remove_instance(gone);
        assert_ne!(room(&editor), before, "the load took room");
        assert_eq!(editor.give_back(mark), (3, 2));
        assert_eq!(
            editor.give_back(mark),
            (0, 0),
            "nothing is given back twice"
        );
        let edit = editor.finish(None).unwrap();
        assert_eq!(
            edit.meshes_added(),
            2,
            "they are published and leave by the same edit"
        );
        assert_eq!(edit.removed(), (4, 2));
        // A mark of an edit since finished gives nothing back, whatever the next one added.
        let later = place(&mut editor, base, 10.0);
        assert_eq!(editor.give_back(mark), (0, 0));
        let next = editor.finish(None).unwrap();
        scene.apply(edit).unwrap();
        scene.apply(next).unwrap();
        for frame in 1..=FRAMES_IN_FLIGHT as u64 + 3 {
            scene.begin_dynamic_frame(frame);
        }
        // The room as before the load, but for the instance the next edit added.
        let (mut tables, roots, shared) = before;
        tables[1] += 1;
        assert_eq!(room(&editor), (tables, roots, shared));
        let live = &scene.dynamic.as_ref().unwrap().instances;
        assert!(live[kept as usize].is_some() && live[later as usize].is_some());
        assert_eq!(
            live.iter().flatten().count(),
            built + 2,
            "the load's instances are out"
        );
        gpu.finish().expect("no validation error");
    }
}
