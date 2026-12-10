//! The village's surroundings past its plan (D-113, #434): the site's own coast and river carried
//! on past the frame, the land level by the plan and rising into hills inland, out to about 6 km,
//! and the sea open beyond to the horizon. A height field in tiles, finer by the plan and coarser
//! out, each cooked and instanced after the plan's own meshes. Before it the sky model's planet
//! ground showed past the plan, a flat beige plane to the horizon.

use forge_geom::procedural::TriMesh;
use forge_procgen::city::example;
use forge_procgen::city::shore::Shore;
use forge_procgen::noise;
use glam::{DVec2, Vec3};

use super::{FAR_DRY, FAR_EARTH, FAR_GROUND, FAR_WOOD, GROUND, Tile, WATER, WATER_LEVEL, world};
use std::collections::HashMap;

/// A tile's side, in the finest cells: sixteen of the coarsest (512 m at the village's 600 m).
const RING_TILE_CELLS: f64 = 64.0;
/// Tiles across.
const RING_TILES: i32 = 24;
/// From a tile's centre to its farthest corner, metres, at most (the finest cell is 8 m or less).
pub(crate) const TILE_REACH: f64 = RING_TILE_CELLS * FINEST * std::f64::consts::FRAC_1_SQRT_2;
/// The first tile's corner on each axis, in the plan's frame (from its north-west corner), in the
/// finest cells: a multiple of the coarsest, so the cells meet the plan's edge at 0 and at its side
/// (−5,888 m at 600 m).
const RING_CORNER_CELLS: f64 = -736.0;
/// The finest cell, by the plan, at most, metres: the plan's side divided into whole cells of it or
/// a little less (8 m at 600 m, 7.95 at 700), so every cell meets its edges; the middle and the
/// coarsest cells twice and four times as wide. At 8 m flat, a side of 700 m fell inside cells.
const FINEST: f64 = 8.0;
/// How far from the plan a tile takes the finest cell, and the middle one, by its nearest point.
const FINE_REACH: f64 = 400.0;
const MIDDLE_REACH: f64 = 2000.0;
/// The open sea past the tiles, out to this far from the plan's middle each way, metres: past the
/// horizon from the start view, 110 m up (37 km).
const FAR_SEA: f64 = 40_000.0;
/// The band past the plan's edge in which the ground goes from the plan's own edge to the
/// surroundings', metres.
const SEAM: f64 = 60.0;
/// The river's half width as the plan's shore draws it: its 90 m, and the shore's margin of three
/// quarters of a 10 m cell each side (`ground_shore`).
const RIVER_HALF: f64 = 0.5 * example::RIVER_WIDTH + 7.5;
/// How far past the plan the land keeps the open land's stochastic tiling, metres.
const STOCHASTIC_REACH: f64 = 150.0;
/// How far from the river its valley's sides reach before the hills stand over them, metres.
const VALLEY_REACH: f64 = 2000.0;
/// The woods' canopy over the ground, metres (D-113 step 2): the wood's crowns seen as one surface.
const CANOPY: f64 = 11.0;
/// The plan's wood grid's cell, metres: where its plants stand, to carry the wood past its edge.
const WOOD_CELL: f64 = 10.0;
/// The fields' parcels' side, metres, on a grid turned and warped a little.
const PARCEL: f64 = 220.0;
/// How far past the plan trees stand on the woods' slopes, metres (the canopy's rise from the
/// plan: its far slope hides behind its top from the ground), and their grid's spacing.
const EDGE_PLANTS_REACH: f64 = 130.0;
const EDGE_PLANT_SPACING: f64 = 6.0;
/// The noise's seed.
const SEED: u64 = 0x0113;

/// A tree past the plan on the woods' slope ([`Surround::edge_plants`]).
pub(crate) struct EdgePlant {
    /// Its place (the plan's frame) and the ground's height there, under the canopy.
    pub(crate) at: DVec2,
    pub(crate) ground: f64,
    /// The plan's species, its height and crown's radius, metres, its turn and its pick.
    pub(crate) species: u16,
    pub(crate) height: f32,
    pub(crate) crown: f32,
    pub(crate) turn: f32,
    pub(crate) pick: u8,
}

/// The woods' cover over which the ground takes the canopy's row: their edge's contour.
const WOOD_EDGE: f64 = 0.5;

/// A vertex of a tile's land: a grid vertex, or where the woods' edge crosses the edge between
/// two (their indices, the lower first).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Corner(usize),
    Cross(usize, usize),
}

/// A cell crossed by the woods' edge cut along it (marching squares): its pieces, each convex,
/// anticlockwise as `ring` is, and whether the woods cover it. `ring` holds the cell's grid
/// vertices anticlockwise, `wood` whether each is in the woods; `centre_wood`, asked only where
/// the woods hold two opposite corners alone, whether they join across the middle.
fn cut_cell(
    ring: [usize; 4],
    wood: [bool; 4],
    centre_wood: impl FnOnce() -> bool,
) -> Vec<(Vec<Mark>, bool)> {
    // The cell's outline with the crossings on its sides; a corner carries its cover.
    let mut outline: Vec<(Mark, Option<bool>)> = Vec::with_capacity(8);
    for e in 0..4 {
        let (a, b) = (ring[e], ring[(e + 1) % 4]);
        outline.push((Mark::Corner(a), Some(wood[e])));
        if wood[e] != wood[(e + 1) % 4] {
            outline.push((Mark::Cross(a.min(b), a.max(b)), None));
        }
    }
    let len = outline.len();
    let cuts: Vec<usize> = (0..len).filter(|&i| outline[i].1.is_none()).collect();
    // From outline[from] to outline[to], both kept, going round.
    let chain = |from: usize, to: usize| {
        let mut marks = vec![outline[from].0];
        let mut i = from;
        while i != to {
            i = (i + 1) % len;
            marks.push(outline[i].0);
        }
        marks
    };
    if cuts.len() == 2 {
        let (a, b) = (cuts[0], cuts[1]);
        let side = |after: usize| outline[(after + 1) % len].1.unwrap_or(false);
        return vec![(chain(a, b), side(a)), (chain(b, a), side(b))];
    }
    // Two opposite corners each side: the corners unlike the middle cut off, the rest one piece.
    let middle = centre_wood();
    let mut pieces = Vec::new();
    let mut rest = Vec::new();
    for i in 0..len {
        match outline[i] {
            (mark, Some(w)) if w != middle => pieces.push((
                vec![
                    outline[(i + len - 1) % len].0,
                    mark,
                    outline[(i + 1) % len].0,
                ],
                w,
            )),
            (mark, _) => rest.push(mark),
        }
    }
    pieces.push((rest, middle));
    pieces
}

/// `0` at `a`, `1` at `b`, smooth between.
fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The surroundings of a plan of side `size` on the example's site: its heights and its tiles.
pub(crate) struct Surround<'a> {
    size: f64,
    /// The finest cell, metres ([`FINEST`] or a little less).
    fine: f64,
    /// The plan's own land and water, for the seam.
    shore: &'a Shore,
    /// The river's centreline from upstream past the tiles to the sea, ordered by x.
    river: Vec<DVec2>,
    /// The plan's cells of [`WOOD_CELL`], row by row: the first plant each holds, its species,
    /// height and crown's radius.
    wood: Vec<Option<(u16, f32, f32)>>,
    /// Cells a side of `wood`.
    wood_side: usize,
}

impl<'a> Surround<'a> {
    /// The surroundings of a plan of side `size` whose shore is `shore` (`ground_shore`), its
    /// wood's plants at `plants`: each one's place (the plan's frame), species, height and crown's
    /// radius.
    pub(crate) fn new(size: f64, shore: &'a Shore, plants: &[(DVec2, u16, f32, f32)]) -> Self {
        let fine = size / (size / FINEST).ceil();
        // Sixty points a frame's width as the site's own, from past the tiles' west edge.
        let upstream = (-RING_CORNER_CELLS * fine / (0.86 * size)).ceil() as i32 + 1;
        let river = (-upstream * 60..=60)
            .map(|i| example::river_at(size, f64::from(i) / 60.0))
            .collect();
        let wood_side = (size / WOOD_CELL).ceil().max(1.0) as usize;
        let mut wood = vec![None; wood_side * wood_side];
        for &(p, species, height, crown) in plants {
            let (x, y) = ((p.x / WOOD_CELL).floor(), (p.y / WOOD_CELL).floor());
            if x >= 0.0 && y >= 0.0 && (x as usize) < wood_side && (y as usize) < wood_side {
                let cell = &mut wood[y as usize * wood_side + x as usize];
                if cell.is_none() {
                    *cell = Some((species, height, crown));
                }
            }
        }
        Self {
            size,
            fine,
            shore,
            river,
            wood,
            wood_side,
        }
    }

    /// The share of the plan's cells within 20 m of `e` (on the plan) that hold a plant.
    fn wood_near(&self, e: DVec2) -> f64 {
        let (cx, cy) = (
            (e.x / WOOD_CELL).floor() as i64,
            (e.y / WOOD_CELL).floor() as i64,
        );
        let side = self.wood_side as i64;
        let (mut held, mut cells) = (0, 0);
        for y in cy - 2..=cy + 2 {
            for x in cx - 2..=cx + 2 {
                if x < 0 || y < 0 || x >= side || y >= side {
                    continue;
                }
                cells += 1;
                held += usize::from(self.wood[(y * side + x) as usize].is_some());
            }
        }
        if cells == 0 {
            0.0
        } else {
            held as f64 / cells as f64
        }
    }

    /// A tile's side, metres.
    fn tile_side(&self) -> f64 {
        RING_TILE_CELLS * self.fine
    }

    /// The first tile's corner on each axis, metres.
    fn corner(&self) -> f64 {
        RING_CORNER_CELLS * self.fine
    }

    /// How far `p` (the plan's frame) lies from the plan, metres: 0 on it.
    fn plan_distance(&self, p: DVec2) -> f64 {
        (p - p.clamp(DVec2::ZERO, DVec2::splat(self.size))).length()
    }

    /// How far `p` lies from the river's centreline, metres, up to [`VALLEY_REACH`] and more.
    fn river_distance(&self, p: DVec2) -> f64 {
        // The centreline runs west to east (its x grows with its parameter): only the stretch
        // within the reach can be nearer than it.
        let lo = self
            .river
            .partition_point(|q| q.x < p.x - VALLEY_REACH)
            .saturating_sub(1);
        let hi = self
            .river
            .partition_point(|q| q.x <= p.x + VALLEY_REACH)
            .min(self.river.len() - 1);
        let mut best = f64::MAX;
        for k in lo..hi {
            let (a, b) = (self.river[k], self.river[k + 1]);
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
            best = best.min((p - (a + ab * t)).length());
        }
        best
    }

    /// The ground's height at `p` (the plan's frame), metres, the woods' canopy on it: under the
    /// water's level where the sea or the river is.
    pub(crate) fn height(&self, p: DVec2) -> f64 {
        self.ground(p).0
    }

    /// How far the woods cover `p`, 0 to 1 (D-113 step 2).
    pub(crate) fn cover(&self, p: DVec2) -> f64 {
        self.ground(p).1
    }

    /// The ground's height at `p` under the woods' canopy.
    fn bare_height(&self, p: DVec2) -> f64 {
        let (h, cover) = self.ground(p);
        h - CANOPY * smoothstep(0.15, 0.85, cover)
    }

    /// Trees standing where the woods' canopy rises or falls within [`EDGE_PLANTS_REACH`] of the
    /// plan (D-113): its slope seen from the plan read as a soft green band, no tree's outline in
    /// it. Each takes the species of a plant at the plan's nearest edge, its height and crown
    /// within 15 %, on a jittered grid of [`EDGE_PLANT_SPACING`], every other place; standing on
    /// the ground under the canopy, so only their crowns show over its slope.
    pub(crate) fn edge_plants(&self) -> Vec<EdgePlant> {
        let reach = EDGE_PLANTS_REACH;
        let side = ((self.size + 2.0 * reach) / EDGE_PLANT_SPACING).ceil() as i32;
        let mut plants = Vec::new();
        for j in 0..side {
            for i in 0..side {
                let h = forge_core::hash::hash_cell2(SEED + 10, i, j);
                let unit = |k: u32| forge_core::hash::unit_f32(h.rotate_left(k)) as f64;
                if unit(0) > 0.5 {
                    continue;
                }
                let p = DVec2::new(
                    -reach + (f64::from(i) + 0.1 + 0.8 * unit(13)) * EDGE_PLANT_SPACING,
                    -reach + (f64::from(j) + 0.1 + 0.8 * unit(29)) * EDGE_PLANT_SPACING,
                );
                let q = self.plan_distance(p);
                if !(8.0..=reach).contains(&q) {
                    continue;
                }
                let cover = self.cover(p);
                if !(0.2..=0.85).contains(&cover) {
                    continue;
                }
                let Some((species, height, crown)) =
                    self.wood_at(p.clamp(DVec2::ZERO, DVec2::splat(self.size)))
                else {
                    continue;
                };
                let scale = (0.85 + 0.3 * unit(41)) as f32;
                plants.push(EdgePlant {
                    at: p,
                    ground: self.bare_height(p),
                    species,
                    height: height * scale,
                    crown: crown * scale,
                    turn: (unit(53) * std::f64::consts::TAU) as f32,
                    // From bits the choice to plant leaves free (it keeps the hash's top bit
                    // at 0): from the top byte the crowns' stretch only narrowed them.
                    pick: (h >> 8) as u8,
                });
            }
        }
        plants
    }

    /// A plant of the plan's cells within 20 m of `e` (on the plan): its species, height and crown.
    fn wood_at(&self, e: DVec2) -> Option<(u16, f32, f32)> {
        let (cx, cy) = (
            (e.x / WOOD_CELL).floor() as i64,
            (e.y / WOOD_CELL).floor() as i64,
        );
        let side = self.wood_side as i64;
        (0..=2i64).find_map(|r| {
            (cy - r..=cy + r).find_map(|y| {
                (cx - r..=cx + r).find_map(|x| {
                    (x >= 0 && y >= 0 && x < side && y < side)
                        .then(|| self.wood[(y * side + x) as usize])
                        .flatten()
                })
            })
        })
    }

    /// The height at `p` with the canopy on it, and the woods' cover there.
    fn ground(&self, p: DVec2) -> (f64, f64) {
        // A micrometre in: the cells' corners on the plan's edges, not quite whole metres where
        // the finest cell is not, stay on them.
        let e = 1e-6;
        let inside = p.x > e && p.y > e && p.x < self.size - e && p.y < self.size - e;
        if inside {
            // A cell across the edge of a plan whose side the cells do not divide: under its ground.
            return (-3.0, 0.0);
        }
        let q = self.plan_distance(p);
        // The hills: none by the plan, rising from 800 m to 3 km out, 150 to 400 m by a broad
        // noise, their crests sharpened; round the tiles' edge a ridge of 300 to 450 m, so
        // nothing past them shows from the plan.
        let broad = 0.5 + 0.5 * noise::fbm(SEED, p.x / 1800.0, p.y / 1800.0, 4, 2.0, 0.5);
        let ridges = noise::ridged(SEED + 1, p.x / 900.0, p.y / 900.0, 3, 2.0, 0.5);
        let hills = (150.0 + 250.0 * broad) * (0.75 + 0.25 * ridges);
        let crest = (300.0 + 150.0 * broad) * smoothstep(4400.0, 5600.0, q);
        // A gentle roll of the land, never under the plan's level: its hollows held water.
        let rolling = 3.0
            * (0.5 + 0.5 * noise::fbm(SEED + 2, p.x / 250.0, p.y / 250.0, 3, 2.0, 0.5))
            * smoothstep(SEAM, 500.0, q);
        let land = (hills * smoothstep(800.0, 3000.0, q)).max(crest) + rolling;
        // A coastal plain: the hills from 700 m inland.
        let sea = example::coast_side(self.size, p);
        let land = land * smoothstep(0.0, 700.0, -sea);
        // The shore: a beach into the sea at 1 in 40 and the sea's floor past it; inland of the
        // beach's first 60 m it no longer holds the land down.
        let shore = WATER_LEVEL - sea / 40.0 + (-sea - 60.0).max(0.0) * 10.0;
        // The river's valley: its channel under the water, a low bank, a flood plain of 40 to
        // 200 m, then sides that steepen as they rise, at 1 in 7 to 1 in 3 by a noise along the
        // valley (straight sides at one slope met at the horizon in a V).
        let off = self.river_distance(p) - RIVER_HALF;
        let plain = 40.0
            + 160.0 * (0.5 + 0.5 * noise::fbm(SEED + 3, p.x / 1500.0, p.y / 1500.0, 2, 2.0, 0.5));
        let slope = 0.14
            + 0.2 * (0.5 + 0.5 * noise::fbm(SEED + 4, p.x / 1100.0, p.y / 1100.0, 3, 2.0, 0.5));
        let side = (off - plain).max(0.0);
        let valley = WATER_LEVEL - 1.5
            + 2.4 * smoothstep(0.0, 25.0, off)
            + 0.004 * off.clamp(0.0, plain)
            + side * slope * (1.0 + side / 1500.0);
        let mut h = land.min(shore).min(valley).max(-30.0);
        let e = p.clamp(DVec2::ZERO, DVec2::splat(self.size));
        if q < SEAM {
            // By the plan, towards its own edge: its land at 0, its water under the water's
            // level, the shore where the plan's wetness is a half (as the plan cuts it).
            let wet = self.shore.wetness(e);
            let edge = (WATER_LEVEL + (0.5 - wet) * 4.0).clamp(WATER_LEVEL - 1.5, 0.0);
            h = edge + (h - edge) * smoothstep(0.0, SEAM, q);
        }
        // The woods (D-113 step 2): the plan's own wood carried 60 to 260 m past its edge where
        // it reaches it (it stopped on the plan's straight edge), and patches on the hills from
        // a kilometre out, fields between; none on the beach and the coastal flats' first 300 m,
        // nor on the river's flood plain; rising over 110 m from the plan's edge, where its own
        // trees stand (risen in 26 m it stood behind them as a wall, its texture streaked down it).
        let depth = 60.0
            + 200.0 * (0.5 + 0.5 * noise::fbm(SEED + 6, p.x / 400.0, p.y / 400.0, 3, 2.0, 0.5));
        let carried = if q < 320.0 {
            smoothstep(0.15, 0.45, self.wood_near(e))
                * (1.0 - smoothstep(depth - 40.0, depth + 40.0, q))
        } else {
            0.0
        };
        let patches = smoothstep(
            0.42,
            0.58,
            0.5 + 0.5 * noise::fbm(SEED + 5, p.x / 900.0, p.y / 900.0, 4, 2.0, 0.5),
        );
        let cover = carried.max(patches * smoothstep(600.0, 1100.0, q))
            * smoothstep(150.0, 400.0, -sea)
            * smoothstep(plain + 20.0, plain + 100.0, off)
            * smoothstep(10.0, 120.0, q);
        (h + CANOPY * smoothstep(0.15, 0.85, cover), cover)
    }

    /// The open land's row at `p` past the plan: fields in parcels of about [`PARCEL`] on a grid
    /// turned and warped a little, each a pasture in the open land's green, dry grass or bare
    /// earth. All one green they read from the air as a lawn round the woods.
    fn field(&self, p: DVec2) -> u8 {
        let warp = DVec2::new(
            noise::fbm(SEED + 7, p.x / 600.0, p.y / 600.0, 2, 2.0, 0.5),
            noise::fbm(SEED + 8, p.x / 600.0, p.y / 600.0, 2, 2.0, 0.5),
        ) * 60.0;
        let (sin, cos) = (0.35f64.sin(), 0.35f64.cos());
        let q = p + warp;
        let turned = DVec2::new(q.x * cos - q.y * sin, q.x * sin + q.y * cos) / PARCEL;
        let hash = forge_core::hash::hash_cell2(
            SEED + 9,
            turned.x.floor() as i32,
            turned.y.floor() as i32,
        );
        let u = forge_core::hash::unit_f32(hash);
        if u < 0.45 {
            FAR_GROUND
        } else if u < 0.8 {
            FAR_DRY
        } else {
            FAR_EARTH
        }
    }

    /// The cell of tile `(x, y)`, metres: by how near the plan its nearest point lies.
    fn cell_of(&self, x: i32, y: i32) -> Option<f64> {
        if !(0..RING_TILES).contains(&x) || !(0..RING_TILES).contains(&y) {
            return None;
        }
        let lo = DVec2::new(
            self.corner() + f64::from(x) * self.tile_side(),
            self.corner() + f64::from(y) * self.tile_side(),
        );
        let hi = lo + DVec2::splat(self.tile_side());
        // The nearest gap between the tile's square and the plan's, 0 where they touch.
        let gap = DVec2::new(
            (lo.x - self.size).max(-hi.x).max(0.0),
            (lo.y - self.size).max(-hi.y).max(0.0),
        )
        .length();
        Some(if gap < FINE_REACH {
            self.fine
        } else if gap < MIDDLE_REACH {
            2.0 * self.fine
        } else {
            4.0 * self.fine
        })
    }

    /// Tile `(x, y)`'s mesh: its land and its water, positions from its centre; none when the
    /// plan covers it.
    pub(crate) fn tile(&self, x: i32, y: i32) -> Option<Tile> {
        let cell = self.cell_of(x, y)?;
        let lo = DVec2::new(
            self.corner() + f64::from(x) * self.tile_side(),
            self.corner() + f64::from(y) * self.tile_side(),
        );
        let n = (self.tile_side() / cell).round() as usize;
        let at = |i: usize, j: usize| lo + DVec2::new(i as f64, j as f64) * cell;
        let grounds: Vec<(f64, f64)> = (0..(n + 1) * (n + 1))
            .map(|k| self.ground(at(k % (n + 1), k / (n + 1))))
            .collect();
        let mut heights: Vec<f64> = grounds.iter().map(|g| g.0).collect();
        let covers: Vec<f64> = grounds.iter().map(|g| g.1).collect();
        // Along an edge shared with a coarser tile, its vertices between the coarser one's lie on
        // the coarser edge's line: no crack between the two.
        let sides = [(-1, 0), (1, 0), (0, -1), (0, 1)];
        for (dx, dy) in sides {
            let Some(other) = self.cell_of(x + dx, y + dy) else {
                continue;
            };
            if other <= cell {
                continue;
            }
            let step = (other / cell).round() as usize;
            for k in 0..=n {
                let along = k % step;
                if along == 0 {
                    continue;
                }
                let (k0, k1) = (k - along, k - along + step);
                let index = |k: usize| match (dx, dy) {
                    (-1, 0) => k * (n + 1),
                    (1, 0) => k * (n + 1) + n,
                    (0, -1) => k,
                    _ => n * (n + 1) + k,
                };
                let t = along as f64 / step as f64;
                heights[index(k)] =
                    heights[index(k0)] + (heights[index(k1)] - heights[index(k0)]) * t;
            }
        }
        let h = |i: usize, j: usize| heights[j * (n + 1) + i];
        let centre_plan = lo + DVec2::splat(self.tile_side() * 0.5);
        let centre = world(self.size, centre_plan, 0.0);
        let mut mesh = TriMesh::default();
        let mut vertex = vec![u32::MAX; (n + 1) * (n + 1)];
        let mut normals: Vec<Option<Vec3>> = vec![None; (n + 1) * (n + 1)];
        let mut crossings: HashMap<(usize, usize), u32> = HashMap::new();
        let plan_point = |k: usize| at(k % (n + 1), k / (n + 1));
        // Where the woods' cover crosses 0.5 along the edge between grid vertices `a < b`.
        let crossing_t = |a: usize, b: usize| {
            ((WOOD_EDGE - covers[a]) / (covers[b] - covers[a])).clamp(0.02, 0.98)
        };
        let normal_of = |normals: &mut Vec<Option<Vec3>>, k: usize| {
            *normals[k].get_or_insert_with(|| self.normal(plan_point(k), cell))
        };
        // A mark's vertex in the mesh: a grid vertex, or a crossing of the woods' edge on the
        // edge between two (shared with the cell on its other side).
        let mut put = |mesh: &mut TriMesh, mark: Mark| -> u32 {
            match mark {
                Mark::Corner(k) => {
                    if vertex[k] == u32::MAX {
                        vertex[k] = mesh.positions.len() as u32;
                        let p = world(self.size, plan_point(k), heights[k]) - centre;
                        mesh.positions.push(p.to_array());
                        let normal = normal_of(&mut normals, k);
                        mesh.normals.push(normal.to_array());
                    }
                    vertex[k]
                }
                Mark::Cross(a, b) => *crossings.entry((a, b)).or_insert_with(|| {
                    let t = crossing_t(a, b);
                    let q = plan_point(a).lerp(plan_point(b), t);
                    let y = heights[a] + (heights[b] - heights[a]) * t;
                    let p = world(self.size, q, y) - centre;
                    let normal = normal_of(&mut normals, a)
                        .lerp(normal_of(&mut normals, b), t as f32)
                        .normalize();
                    mesh.positions.push(p.to_array());
                    mesh.normals.push(normal.to_array());
                    (mesh.positions.len() - 1) as u32
                }),
            }
        };
        let mark_point = |mark: Mark| match mark {
            Mark::Corner(k) => plan_point(k),
            Mark::Cross(a, b) => plan_point(a).lerp(plan_point(b), crossing_t(a, b)),
        };
        // The open land's row at `q`: by the plan its own row, its stochastic tiling and all, so
        // the plan's ground goes on without a seam; further out the fields' rows without it, which
        // cost less where the texture is far and small (`FAR_GROUND`).
        let open = |q: DVec2| {
            if self.plan_distance(q) < STOCHASTIC_REACH {
                GROUND
            } else {
                self.field(q)
            }
        };
        let mut water = TriMesh::default();
        for j in 0..n {
            for i in 0..n {
                let (c0, c1) = (at(i, j), at(i + 1, j + 1));
                // A cell the plan covers whole: the plan's own ground is there.
                let e = 1e-6;
                if c0.x >= -e && c0.y >= -e && c1.x <= self.size + e && c1.y <= self.size + e {
                    continue;
                }
                let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                let hs = corners.map(|(a, b)| h(a, b));
                let low = hs.iter().copied().fold(f64::MAX, f64::min);
                let high = hs.iter().copied().fold(f64::MIN, f64::max);
                if low < WATER_LEVEL {
                    let quad =
                        corners.map(|(a, b)| world(self.size, at(a, b), WATER_LEVEL) - centre);
                    flat_quad(&mut water, quad);
                }
                if high < WATER_LEVEL - 0.05 {
                    continue;
                }
                // The cell's corners anticlockwise seen from above (the plan's y runs south, the
                // world's z too): (i, j), (i, j + 1), (i + 1, j + 1), (i + 1, j).
                let ring =
                    [(i, j), (i, j + 1), (i + 1, j + 1), (i + 1, j)].map(|(a, b)| b * (n + 1) + a);
                let wood = ring.map(|k| covers[k] > WOOD_EDGE);
                if wood.iter().all(|&w| w == wood[0]) {
                    // One cover over the cell: its two triangles, as they always were.
                    let land = if wood[0] {
                        FAR_WOOD
                    } else {
                        open((c0 + c1) * 0.5)
                    };
                    // Added in the order they always were: (i, j), (i + 1, j), (i + 1, j + 1),
                    // (i, j + 1).
                    let [v0, v1, v2, v3] = [ring[0], ring[3], ring[2], ring[1]]
                        .map(|k| put(&mut mesh, Mark::Corner(k)));
                    mesh.indices.extend([v0, v3, v1, v1, v3, v2]);
                    mesh.sections.extend([land, land]);
                    continue;
                }
                // The woods' edge crosses the cell: cut along it (marching squares), so the edge
                // follows the cover's contour, not the cells' sides. Per cell, the woods and the
                // fields met in a staircase of squares, read from the hills' distance as saw teeth.
                for (marks, is_wood) in cut_cell(ring, wood, || {
                    ring.iter().map(|&k| covers[k]).sum::<f64>() * 0.25 > WOOD_EDGE
                }) {
                    let points: Vec<DVec2> = marks.iter().map(|&m| mark_point(m)).collect();
                    let centroid =
                        points.iter().fold(DVec2::ZERO, |s, &q| s + q) / points.len() as f64;
                    let land = if is_wood { FAR_WOOD } else { open(centroid) };
                    let ids: Vec<u32> = marks.iter().map(|&m| put(&mut mesh, m)).collect();
                    for k in 1..ids.len() - 1 {
                        mesh.indices.extend([ids[0], ids[k], ids[k + 1]]);
                        mesh.sections.push(land);
                    }
                }
            }
        }
        // The water after the land, one mesh: its triangles' sections the water's.
        let base = mesh.positions.len() as u32;
        mesh.positions.extend(water.positions);
        mesh.normals.extend(water.normals);
        mesh.indices.extend(water.indices.iter().map(|i| i + base));
        mesh.sections.extend(water.sections);
        if mesh.indices.is_empty() {
            return None;
        }
        let mut tile = Tile::new(centre);
        tile.ground = mesh;
        Some(tile)
    }

    /// The ground's normal at `p`, from its heights `cell` metres either way.
    fn normal(&self, p: DVec2, cell: f64) -> Vec3 {
        // A neighbour on the plan stands at its placeholder 3 m under the plan's ground: the slope
        // is taken on the other side alone there. Taken across, the cells along the plan's edges
        // leaned 10° towards it and stood a third darker in a low sun (a review, 2026-12-10).
        let e = 1e-6;
        let on_plan = |q: DVec2| q.x > e && q.y > e && q.x < self.size - e && q.y < self.size - e;
        let slope = |axis: DVec2| {
            let (ahead, behind) = (p + axis * cell, p - axis * cell);
            match (on_plan(ahead), on_plan(behind)) {
                (false, false) => (self.height(ahead) - self.height(behind)) / (2.0 * cell),
                (true, false) => (self.height(p) - self.height(behind)) / cell,
                (false, true) => (self.height(ahead) - self.height(p)) / cell,
                (true, true) => 0.0,
            }
        };
        // The plan's x is the world's x and its y the world's z.
        Vec3::new(-slope(DVec2::X) as f32, 1.0, -slope(DVec2::Y) as f32).normalize()
    }

    /// Every tile of the surroundings, then the open sea past them: on `threads` threads, in
    /// order.
    pub(crate) fn tiles(&self, threads: usize) -> Vec<Tile> {
        let count = (RING_TILES * RING_TILES) as usize;
        let mut tiles: Vec<Tile> = super::par_map(count, threads, None, |k| {
            self.tile(k as i32 % RING_TILES, k as i32 / RING_TILES)
        })
        .into_iter()
        .flatten()
        .collect();
        tiles.push(self.far_sea());
        tiles
    }

    /// The sea past the tiles, out to [`FAR_SEA`] from the plan's middle: four flat bands.
    fn far_sea(&self) -> Tile {
        let middle = DVec2::splat(self.size * 0.5);
        let centre = world(self.size, middle, 0.0);
        let (far_lo, far_hi) = (middle.x - FAR_SEA, middle.x + FAR_SEA);
        let (lo, hi) = (
            self.corner(),
            self.corner() + f64::from(RING_TILES) * self.tile_side(),
        );
        let mut mesh = TriMesh::default();
        for (x0, y0, x1, y1) in [
            (far_lo, far_lo, far_hi, lo),
            (far_lo, hi, far_hi, far_hi),
            (far_lo, lo, lo, hi),
            (hi, lo, far_hi, hi),
        ] {
            let quad = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                .map(|(x, y)| world(self.size, DVec2::new(x, y), WATER_LEVEL) - centre);
            flat_quad(&mut mesh, quad);
        }
        let mut tile = Tile::new(centre);
        tile.ground = mesh;
        tile
    }
}

/// A flat quad of water facing up, its corners in the plan's turn (x east, then south).
fn flat_quad(mesh: &mut TriMesh, quad: [Vec3; 4]) {
    let base = mesh.positions.len() as u32;
    for p in quad {
        mesh.positions.push(p.to_array());
        mesh.normals.push(Vec3::Y.to_array());
    }
    // As the land's cells: anticlockwise from above.
    mesh.indices
        .extend([base, base + 3, base + 1, base + 1, base + 3, base + 2]);
    mesh.sections.extend([WATER, WATER]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_procgen::city::example;

    fn site_and_shore() -> (forge_procgen::city::Site, Shore) {
        let site = example::site(600.0, 10.0);
        let shore = Shore::new(&site, 7.5);
        (site, shore)
    }

    /// At the plan's edge the surroundings take the plan's own state: its land at 0, its water
    /// under the water's level.
    #[test]
    fn the_seam_takes_the_plans_edge() {
        let (_, shore) = site_and_shore();
        let s = Surround::new(600.0, &shore, &[]);
        let mut land = 0;
        let mut wet = 0;
        for k in 0..=75 {
            let along = f64::from(k) * 8.0;
            for p in [
                DVec2::new(along, 0.0),
                DVec2::new(along, 600.0),
                DVec2::new(0.0, along),
                DVec2::new(600.0, along),
            ] {
                let h = s.height(p);
                let w = shore.wetness(p);
                if w < 0.3 {
                    assert!((h - 0.0).abs() < 1e-9, "land at {p}: {h}");
                    land += 1;
                } else if w > 0.6 {
                    assert!(h < WATER_LEVEL, "water at {p}: {h}");
                    wet += 1;
                }
            }
        }
        // The river leaves the west edge and the sea meets the south and east ones.
        assert!(land > 200 && wet > 10, "land {land}, wet {wet}");
    }

    /// At a side the finest cell of 8 m does not divide (700 m), the cells still meet the plan's
    /// edges: no cell straddles them, and none of the surroundings' land stands on the plan.
    #[test]
    fn the_cells_meet_the_edges_of_a_plan_of_any_side() {
        let site = example::site(700.0, 10.0);
        let shore = Shore::new(&site, 7.5);
        let s = Surround::new(700.0, &shore, &[]);
        assert!((s.fine - 700.0 / 88.0).abs() < 1e-12);
        for edge in [0.0, 700.0] {
            let k = (edge - s.corner()) / s.fine;
            assert!((k - k.round()).abs() < 1e-9, "{edge}: {k}");
        }
        let half = 350.0_f32;
        for (x, y) in [(11, 11), (12, 12), (12, 11)] {
            let Some(tile) = s.tile(x, y) else { continue };
            for tri in tile.ground.indices.chunks(3) {
                let c = tri
                    .iter()
                    .map(|&i| tile.centre + Vec3::from(tile.ground.positions[i as usize]))
                    .fold(Vec3::ZERO, |a, b| a + b / 3.0);
                let (px, py) = (c.x + half, c.z + half);
                assert!(
                    !(px > 0.5 && py > 0.5 && px < 699.5 && py < 699.5),
                    "a triangle on the plan at {px}, {py}"
                );
                // No vertex sunk under the plan's edge (the inside rule's 3 m) outside it.
                for &i in tri {
                    let p = tile.centre + Vec3::from(tile.ground.positions[i as usize]);
                    let (qx, qy) = (p.x + half, p.z + half);
                    let outside = qx < -0.01 || qy < -0.01 || qx > 700.01 || qy > 700.01;
                    if outside || qx.abs() < 0.01 || qy.abs() < 0.01 || (qx - 700.0).abs() < 0.01 {
                        assert!(p.y > -2.9, "a vertex sunk at {qx}, {qy}: {}", p.y);
                    }
                }
            }
        }
    }

    /// Along the plan's edges, where the ground is level at its edge, the normals stand straight up:
    /// a slope taken across the edge leaned them towards the plan's placeholder under its ground.
    #[test]
    fn the_normals_at_the_plans_edge_stand_up_on_level_ground() {
        let (_, shore) = site_and_shore();
        let s = Surround::new(600.0, &shore, &[]);
        for x in [100.0, 200.0, 300.0] {
            let p = DVec2::new(x, 0.0);
            if shore.wetness(p) > 0.1 {
                continue;
            }
            let n = s.normal(p, 8.0);
            assert!(n.y > 0.995, "at {p}: {n}");
        }
    }

    /// The sea opens to the south-east as far as the tiles go, the hills rise inland to the north
    /// and west, and the river runs on upstream under the water's level.
    #[test]
    fn the_sea_opens_south_east_and_the_hills_rise_inland() {
        let (_, shore) = site_and_shore();
        let s = Surround::new(600.0, &shore, &[]);
        for p in [DVec2::new(5000.0, 5000.0), DVec2::new(3000.0, 1500.0)] {
            assert!(s.height(p) < WATER_LEVEL, "sea at {p}");
        }
        for p in [
            DVec2::new(300.0, -5000.0),
            DVec2::new(-5000.0, -5000.0),
            DVec2::new(-5000.0, 300.0),
        ] {
            let h = s.height(p);
            assert!(h > 150.0 && h < 500.0, "hill at {p}: {h}");
        }
        for t in [-2.0, -5.0, -9.0] {
            let p = example::river_at(600.0, t);
            assert!(s.height(p) < WATER_LEVEL, "river at {p}");
        }
    }

    /// The woods' edge follows the cover's contour through the cells: every vertex of a woods
    /// triangle stands in the woods or on their edge, every vertex of a field's outside them or on
    /// it. Per cell, a cell took the woods by its middle alone, and the edge ran along the cells'
    /// sides (in these tiles, cells of 8 and 16 m).
    #[test]
    fn the_woods_edge_follows_the_cover_not_the_cells() {
        let (_, shore) = site_and_shore();
        let s = Surround::new(600.0, &shore, &[]);
        let half = 300.0;
        let (mut edge_triangles, mut across) = (0, 0);
        for (x, y) in [(11, 10), (10, 10), (12, 10), (11, 9), (9, 11), (10, 9)] {
            let Some(tile) = s.tile(x, y) else { continue };
            let g = &tile.ground;
            for (tri, &section) in g.indices.chunks(3).zip(&g.sections) {
                if section == WATER {
                    continue;
                }
                let covers: Vec<f64> = tri
                    .iter()
                    .map(|&i| {
                        let p = tile.centre + Vec3::from(g.positions[i as usize]);
                        s.cover(DVec2::new(f64::from(p.x) + half, f64::from(p.z) + half))
                    })
                    .collect();
                let on_edge = covers.iter().any(|c| (c - WOOD_EDGE).abs() < 0.02);
                edge_triangles += usize::from(on_edge);
                let wrong = if section == FAR_WOOD {
                    covers.iter().any(|&c| c < WOOD_EDGE - 0.02)
                } else {
                    covers.iter().any(|&c| c > WOOD_EDGE + 0.02)
                };
                across += usize::from(wrong);
            }
        }
        assert!(
            edge_triangles > 100,
            "{edge_triangles} triangles on the woods' edge"
        );
        assert_eq!(across, 0, "triangles across the woods' edge");
    }

    /// A cell cut by the woods' edge: its pieces cover it once, anticlockwise.
    #[test]
    fn a_cut_cell_is_covered_once() {
        let corner = |k: usize| DVec2::new([0.0, 0.0, 1.0, 1.0][k], [0.0, 1.0, 1.0, 0.0][k]);
        let point = |m: Mark| match m {
            Mark::Corner(k) => corner(k),
            Mark::Cross(a, b) => corner(a).lerp(corner(b), 0.5),
        };
        for bits in 1..15_u32 {
            for middle in [false, true] {
                let wood = [0, 1, 2, 3].map(|k| bits >> k & 1 == 1);
                let pieces = cut_cell([0, 1, 2, 3], wood, || middle);
                let mut area = 0.0;
                for (marks, _) in &pieces {
                    let q: Vec<DVec2> = marks.iter().map(|&m| point(m)).collect();
                    for k in 1..q.len() - 1 {
                        // Anticlockwise as the ring is: (0,0), (0,1), (1,1), (1,0).
                        let a = (q[k] - q[0]).perp_dot(q[k + 1] - q[0]) * -0.5;
                        assert!(a > 0.0, "{bits:04b} {middle}: a piece turns the wrong way");
                        area += a;
                    }
                }
                assert!(
                    (area - 1.0).abs() < 1e-9,
                    "{bits:04b} {middle}: area {area}"
                );
            }
        }
    }

    /// The woods cover part of the hills, none of the sea, the beach or the river, and carry the
    /// plan's wood past its edge where it reaches it.
    #[test]
    fn the_woods_cover_the_hills_and_carry_the_plans_wood_on() {
        let (_, shore) = site_and_shore();
        // A wood along the plan's north edge, from its west corner to its middle.
        let plants: Vec<(DVec2, u16, f32, f32)> = (0..30)
            .flat_map(|x| {
                (0..4).map(move |y| {
                    let p = DVec2::new(f64::from(x) * 10.0 + 5.0, f64::from(y) * 10.0 + 5.0);
                    (p, 3, 10.0, 3.0)
                })
            })
            .collect();
        let s = Surround::new(600.0, &shore, &plants);
        // On the hills, a share of the land wooded.
        let mut wooded = 0;
        let mut land = 0;
        for y in 0..40 {
            for x in 0..40 {
                let p = DVec2::new(
                    -5500.0 + f64::from(x) * 120.0,
                    -5500.0 + f64::from(y) * 60.0,
                );
                if s.height(p) > 5.0 {
                    land += 1;
                    wooded += usize::from(s.cover(p) > 0.5);
                }
            }
        }
        let share = wooded as f64 / land as f64;
        assert!((0.2..0.8).contains(&share), "wooded {share}");
        // None on the sea, nor on the river.
        assert!(s.cover(DVec2::new(4000.0, 4000.0)) < 0.01);
        assert!(s.cover(example::river_at(600.0, -4.0)) < 0.01);
        // Past the wooded stretch of the north edge the wood goes on; past the bare one not.
        let most = |x: f64| {
            (1..60)
                .map(|k| s.cover(DVec2::new(x, -5.0 * f64::from(k))))
                .fold(0.0, f64::max)
        };
        assert!(most(150.0) > 0.5, "{}", most(150.0));
        assert!(most(500.0) < 0.5, "{}", most(500.0));
        // Not on the edge itself.
        assert!(s.cover(DVec2::new(150.0, -1.0)) < 0.05);
        // Trees on the carried wood's slopes, of the edge's species, off the plan, standing under
        // the canopy; none past the bare stretch.
        let edge = s.edge_plants();
        assert!(edge.len() > 50 && edge.len() < 5000, "{}", edge.len());
        for e in &edge {
            assert_eq!(e.species, 3);
            assert!(s.plan_distance(e.at) >= 8.0);
            assert!(e.ground <= s.height(e.at) + 1e-9);
            assert!(e.at.x < 420.0, "a tree past the bare edge at {}", e.at);
        }
    }

    /// No land of the surroundings stands on the plan, and where a fine tile meets a coarser one
    /// their edges' heights agree at every vertex of the finer.
    #[test]
    fn the_tiles_leave_the_plan_and_meet_without_cracks() {
        let (_, shore) = site_and_shore();
        let s = Surround::new(600.0, &shore, &[]);
        let size = 600.0_f32;
        let half = size * 0.5;
        for (x, y) in [(11, 11), (12, 12), (10, 11)] {
            let Some(tile) = s.tile(x, y) else { continue };
            for tri in tile.ground.indices.chunks(3) {
                let c = tri
                    .iter()
                    .map(|&i| tile.centre + Vec3::from(tile.ground.positions[i as usize]))
                    .fold(Vec3::ZERO, |a, b| a + b / 3.0);
                let (px, py) = (c.x + half, c.z + half);
                assert!(
                    !(px > 0.5 && py > 0.5 && px < size - 0.5 && py < size - 0.5),
                    "a triangle on the plan at {px}, {py}"
                );
            }
        }
        // Tiles (11, 10) and (11, 9), north of the plan on dry land: the finest and the middle
        // cell meet between them.
        let (fine, coarse) = (s.cell_of(11, 10).unwrap(), s.cell_of(11, 9).unwrap());
        assert!(fine < coarse, "{fine} against {coarse}");
        let a = s.tile(11, 10).unwrap();
        let b = s.tile(11, 9).unwrap();
        let edge_y = s.corner() + 10.0 * s.tile_side();
        let on_edge = |t: &Tile| -> Vec<(i64, f32)> {
            let mut v: Vec<(i64, f32)> = t
                .ground
                .positions
                .iter()
                .map(|p| t.centre + Vec3::from(*p))
                .filter(|p| {
                    ((f64::from(p.z) + 300.0) - edge_y).abs() < 1e-3 && p.y > WATER_LEVEL as f32
                })
                .map(|p| ((f64::from(p.x) * 1000.0).round() as i64, p.y))
                .collect();
            v.sort_by_key(|e| e.0);
            v.dedup_by_key(|e| e.0);
            v
        };
        let (fa, fb) = (on_edge(&a), on_edge(&b));
        assert!(!fb.is_empty());
        assert!(fa.len() > fb.len(), "{} against {}", fa.len(), fb.len());
        // Each of the fine tile's edge vertices lies on the coarse tile's edge line.
        for &(x, y) in &fa {
            let i = fb.partition_point(|e| e.0 < x);
            if i == 0 || i >= fb.len() {
                continue;
            }
            let (x0, y0) = fb[i - 1];
            let (x1, y1) = fb[i];
            let t = if x1 == x0 {
                0.0
            } else {
                (x - x0) as f32 / (x1 - x0) as f32
            };
            let on_line = y0 + (y1 - y0) * t;
            assert!(
                (y - on_line).abs() < 0.02,
                "crack at x {x}: {y} against {on_line}"
            );
        }
    }
}
