//! Cubes for what the screen cannot show (D-108, step 3): what a reflected ray meets when it misses.
//!
//! A cube is a volume of the scene (a room, say) and a point inside it the scene is drawn from, six
//! faces, into one tile of an octahedral atlas whose mips are the roughness. A point inside a
//! volume reads its cube, the ray taken to the volume's walls and back to the cube's point; a point
//! inside none reads the sky.
//!
//! This file is the part that needs no GPU: which cubes have tiles, which faces to draw this frame.
//! [`crate::MeshletRenderer`] records the passes.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3};

/// Texels along a side of a tile, at the atlas's level 0.
pub const CUBE_TILE_TEXELS: u32 = 256;
/// Tiles along a side of the atlas.
pub const CUBE_TILES: u32 = 8;
/// Texels along a side of the atlas.
pub const CUBE_ATLAS_TEXELS: u32 = CUBE_TILES * CUBE_TILE_TEXELS;
/// The atlas's levels: level 0 a mirror, to the roughest that reads it, and last the diffuse light.
pub const CUBE_LEVELS: u32 = 6;
/// Rounds a new cube is drawn after its first, each lit by the ambient of the one before.
const BOUNCE_ROUNDS: u8 = 3;
/// The most cubes the atlas holds.
pub const CUBE_CAPACITY: usize = (CUBE_TILES * CUBE_TILES) as usize;
/// The most cubes the shading looks through (`CubeSet` in `meshlet.slang`).
pub const CUBE_LIST: usize = 32;
/// Texels of a face as it is drawn.
pub const CUBE_FACE_TEXELS: u32 = 256;
/// How far from a cube's point a face begins, metres.
const CUBE_NEAR: f32 = 0.1;
/// Frames over which a cube's weight in the shading rises from none to whole once its six faces are
/// drawn: a street cube made where the camera stands took over the facades round it at once, a
/// step the eye catches as the camera walks (D-108, step 4).
const FADE_IN_FRAMES: u32 = 45;
/// Where a cube's faces are drawn from, off the point it stands for: a centimetre or two along each
/// axis, by amounts no metre grid holds. A vertex in a face's own plane (w = 0: a street's middle
/// line under a cube placed on it) made its triangle's barycentrics infinite, and the ground's
/// pixels there came out NaN.
const EYE_OFF_THE_GRID: Vec3 = Vec3::new(0.0193, 0.0117, 0.0151);
/// How near the camera a cube must be to be drawn, metres: past this, what it holds is not wanted.
const CUBE_REACH: f32 = 96.0;
/// The least distance a face sees, metres, whatever the volume's size.
const LEAST_FACE_REACH: f32 = 64.0;
/// Frames between the starts of a cube's rounds of drawing, however often what it holds changes.
const ROUND_APART: u32 = 240;
/// How far the camera goes from every street cube before one is made where it stands, metres.
const STREET_SPACING: f32 = 32.0;
/// A street cube's volume round its point, metres: what it stands for. Its light fades to the open
/// sky's over its outer 8 m (`cube_pick`), so no line shows where it ends.
const STREET_HALF: Vec3 = Vec3::new(40.0, 40.0, 40.0);
/// The most street cubes kept: of the atlas's tiles, the others are the rooms'.
const MOST_STREET_CUBES: usize = 40;
/// The sun's turn past which a cube is drawn again, as the cosine of the angle.
const SUN_MOVED_COSINE: f32 = 0.9962; // 5 degrees

/// A cube's six faces: where each looks, and which way is up.
const FACES: [(Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::Y),
    (Vec3::NEG_X, Vec3::Y),
    (Vec3::Y, Vec3::Z),
    (Vec3::NEG_Y, Vec3::Z),
    (Vec3::Z, Vec3::Y),
    (Vec3::NEG_Z, Vec3::Y),
];

/// A volume a cube stands for: a box standing upright, turned about the vertical with its room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubeVolume {
    /// The point its faces are drawn from, in the scene frame.
    pub center: Vec3,
    /// Its lowest corner, in its own frame ([`CubeVolume::turned`]): the walls a reflected ray is
    /// taken to.
    pub min: Vec3,
    /// Its highest corner, in its own frame.
    pub max: Vec3,
    /// Its x axis on the ground, a unit (x, z) of the scene frame: `Vec2::X` for a box along
    /// the scene's axes. A room's box takes its room's (#415): an upright box along the scene's
    /// axes round a room that stands turned reaches out through its walls, and the house's
    /// front and the ground beside it took the room's light.
    pub axis: Vec2,
}

impl CubeVolume {
    /// A box along the scene's axes, from `min` to `max`, its faces drawn from `center`.
    pub fn aligned(center: Vec3, min: Vec3, max: Vec3) -> Self {
        Self {
            center,
            min,
            max,
            axis: Vec2::X,
        }
    }

    /// The upright box of a room whose floor is the quad `corners` (x, z of the scene frame, in
    /// order round it), from `floor` to `ceiling`: turned along the quad's first edge, as wide and
    /// as deep as the quad reaches in that frame, its faces drawn from its middle.
    pub fn of_room(corners: [Vec2; 4], floor: f32, ceiling: f32) -> Self {
        let axis = (corners[1] - corners[0]).try_normalize().unwrap_or(Vec2::X);
        let mut v = Self {
            center: Vec3::ZERO,
            min: Vec3::ZERO,
            max: Vec3::ZERO,
            axis,
        };
        let turned = corners.map(|c| v.turned(Vec3::new(c.x, 0.0, c.y)));
        let lo = turned.iter().fold(Vec3::splat(f32::MAX), |a, b| a.min(*b));
        let hi = turned.iter().fold(Vec3::splat(f32::MIN), |a, b| a.max(*b));
        v.min = Vec3::new(lo.x, floor, lo.z);
        v.max = Vec3::new(hi.x, ceiling, hi.z);
        let middle = corners.iter().fold(Vec2::ZERO, |a, b| a + *b) * 0.25;
        v.center = Vec3::new(middle.x, (floor + ceiling) * 0.5, middle.y);
        v
    }

    /// `point` of the scene frame in the volume's own: the scene's turned about the vertical so
    /// that x runs along [`CubeVolume::axis`]. `cube_turned` in the shaders.
    pub fn turned(&self, point: Vec3) -> Vec3 {
        Vec3::new(
            point.x * self.axis.x + point.z * self.axis.y,
            point.y,
            point.z * self.axis.x - point.x * self.axis.y,
        )
    }

    /// The point its faces are drawn from, and the shading reads them from: its centre, off the
    /// grid ([`EYE_OFF_THE_GRID`]).
    fn eye(&self) -> Vec3 {
        self.center + EYE_OFF_THE_GRID
    }

    /// How far `point` lies outside it, 0 inside.
    fn distance(&self, point: Vec3) -> f32 {
        let point = self.turned(point);
        ((self.min - point).max(point - self.max))
            .max(Vec3::ZERO)
            .length()
    }
}

/// Mirrors `Cube` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuCube {
    /// The point its faces were drawn from; w, its weight in the shading as it fades in (0 to 1).
    pub center: [f32; 4],
    /// Its lowest corner.
    pub min: [f32; 4],
    /// Its highest corner.
    pub max: [f32; 4],
    /// Its tile in the atlas's level 0, in tiles: x, y; 1 if it has been drawn whole; and 1 for a
    /// room's (what stands for a place), 0 for a street cube's, which a room comes before.
    pub tile: [u32; 4],
}

/// Mirrors `CubeSet` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuCubeSet {
    /// The atlas's sampled index.
    pub image: u32,
    /// Cubes that follow.
    pub count: u32,
    /// Keeps what follows on 16 bytes.
    pub pad: [u32; 2],
    /// The nearest cubes.
    pub cubes: [GpuCube; CUBE_LIST],
}

/// One face to draw this frame.
#[derive(Clone, Copy, Debug)]
pub struct CubeDraw {
    /// Which cube of those given.
    pub cube: usize,
    /// Which of its six faces.
    pub face: u32,
    /// Its tile, in tiles.
    pub tile: [u32; 2],
    /// The point it is drawn from, in the scene frame.
    pub center: Vec3,
    /// From a point relative to `center` to the face's clip space.
    pub view_proj: Mat4,
    /// Its view alone.
    pub view: Mat4,
    /// Where it looks.
    pub forward: Vec3,
    /// Its near plane, metres.
    pub near: f32,
    /// Its projection's scale.
    pub scale: f32,
    /// How far it sees, metres: well past its volume's walls.
    pub reach: f32,
}

/// A frame's work on the cubes.
#[derive(Clone, Debug, Default)]
pub struct CubePlan {
    /// The faces to draw.
    pub draws: Vec<CubeDraw>,
    /// Tiles whose six faces are new: their mips are to be made after the draws.
    pub finished: Vec<[u32; 2]>,
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    tile: [u32; 2],
    /// The faces to draw again, a bit each.
    waiting: u8,
    /// The faces of this round already drawn.
    fresh: u8,
    /// Whether all six have been drawn at least once.
    whole: bool,
    /// The sun it was last drawn under.
    sun: Vec3,
    /// It is to be drawn again when this round is over and enough frames have gone.
    again: bool,
    /// Frames since its last round began.
    since_round: u32,
    /// Rounds still to be drawn at once, for the light to build up.
    bounces: u8,
    /// Frames it has been whole: its weight in the shading rises with them to 1 over
    /// [`FADE_IN_FRAMES`].
    shown: u32,
}

/// The cubes' state.
#[derive(Clone, Debug, Default)]
pub struct CubeSet {
    volumes: Vec<CubeVolume>,
    /// Per volume, whether it is a street cube made where the camera stood.
    street: Vec<bool>,
    slots: Vec<Option<Slot>>,
    free: Vec<[u32; 2]>,
    /// Nearest first, the frame's order.
    near: Vec<usize>,
}

impl CubeSet {
    /// None yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The cubes the scene has, which forgets what was drawn.
    pub fn set_volumes(&mut self, volumes: Vec<CubeVolume>) {
        self.slots = vec![None; volumes.len()];
        self.street = vec![false; volumes.len()];
        self.volumes = volumes;
        self.free = (0..CUBE_TILES)
            .rev()
            .flat_map(|y| (0..CUBE_TILES).rev().map(move |x| [x, y]))
            .collect();
        self.near.clear();
    }

    /// How many cubes the scene gave.
    pub fn len(&self) -> usize {
        self.volumes.len()
    }

    /// Whether the scene gave none.
    pub fn is_empty(&self) -> bool {
        self.volumes.is_empty()
    }

    /// Where the camera has gone far enough from every street cube, one more where it stands: a
    /// place the camera stands in is one with a view, which a point on a grid need not be.
    fn place_street_cube(&mut self, camera: Vec3) {
        let far_from_all = self
            .volumes
            .iter()
            .zip(&self.street)
            .all(|(v, street)| !*street || v.center.distance(camera) >= STREET_SPACING);
        if !far_from_all {
            return;
        }
        if self.street.iter().filter(|s| **s).count() >= MOST_STREET_CUBES {
            // The one furthest off goes.
            let furthest = (0..self.volumes.len())
                .filter(|i| self.street[*i])
                .max_by(|a, b| {
                    let (da, db) = (
                        self.volumes[*a].center.distance(camera),
                        self.volumes[*b].center.distance(camera),
                    );
                    da.total_cmp(&db).then(a.cmp(b))
                });
            if let Some(i) = furthest {
                if let Some(slot) = self.slots[i].take() {
                    self.free.push(slot.tile);
                }
                self.volumes.swap_remove(i);
                self.street.swap_remove(i);
                self.slots.swap_remove(i);
            }
        }
        self.volumes.push(CubeVolume::aligned(
            camera,
            camera - STREET_HALF,
            camera + STREET_HALF,
        ));
        self.street.push(true);
        self.slots.push(None);
    }

    /// Every cube is to be drawn again.
    pub fn invalidate(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            slot.waiting = 0x3F;
        }
    }

    /// This frame's work. `camera` and `changed` (spheres where what stays has changed) in the
    /// scene frame, `sun` the direction to it; `budget` the faces it may draw; `bounced`, that a
    /// new cube is drawn over again, each round lit by the last (nothing else lights its rooms).
    pub fn plan(
        &mut self,
        camera: Vec3,
        sun: Vec3,
        changed: &[(Vec3, f32)],
        budget: usize,
        bounced: bool,
    ) -> CubePlan {
        if bounced {
            self.place_street_cube(camera);
        }
        // The nearest have tiles: those further give theirs up.
        let mut order: Vec<usize> = (0..self.volumes.len()).collect();
        let volumes = &self.volumes;
        order.sort_by(|a, b| {
            let (da, db) = (volumes[*a].distance(camera), volumes[*b].distance(camera));
            da.total_cmp(&db).then(a.cmp(b))
        });
        for &i in order.iter().skip(CUBE_CAPACITY) {
            if let Some(slot) = self.slots[i].take() {
                self.free.push(slot.tile);
            }
        }
        for &i in order.iter().take(CUBE_CAPACITY) {
            if self.slots[i].is_none() {
                let Some(tile) = self.free.pop() else {
                    continue;
                };
                self.slots[i] = Some(Slot {
                    tile,
                    waiting: 0x3F,
                    fresh: 0,
                    whole: false,
                    sun,
                    again: false,
                    since_round: 0,
                    bounces: if bounced { BOUNCE_ROUNDS } else { 0 },
                    shown: 0,
                });
            }
        }
        for (slot, volume) in self.slots.iter_mut().zip(&self.volumes) {
            let Some(slot) = slot else {
                continue;
            };
            let touched = changed.iter().any(|(c, r)| volume.distance(*c) <= *r);
            slot.since_round = slot.since_round.saturating_add(1);
            if slot.whole {
                slot.shown = slot.shown.saturating_add(1);
            }
            if touched || slot.sun.dot(sun) < SUN_MOVED_COSINE {
                slot.again = true;
                slot.sun = sun;
            }
            if slot.waiting == 0 && slot.fresh == 0 && slot.whole && slot.bounces > 0 {
                slot.bounces -= 1;
                slot.waiting = 0x3F;
            }
            // Whatever keeps changing, a round that has begun is finished.
            if slot.again && slot.waiting == 0 && slot.since_round >= ROUND_APART {
                slot.again = false;
                slot.since_round = 0;
                slot.waiting = 0x3F;
            }
        }
        self.near = order;
        let mut plan = CubePlan::default();
        let mut left = budget;
        for &i in &self.near {
            let volume = self.volumes[i];
            if volume.distance(camera) > CUBE_REACH {
                // The rest are further still.
                break;
            }
            let Some(slot) = self.slots[i].as_mut() else {
                continue;
            };
            for face in 0..6u32 {
                let bit = 1u8 << face;
                if slot.waiting & bit == 0 {
                    continue;
                }
                if left == 0 {
                    break;
                }
                left -= 1;
                slot.waiting &= !bit;
                slot.fresh |= bit;
                let (forward, up) = FACES[face as usize];
                let view = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, forward, up);
                let projection = glam::camera::rh::proj::directx::perspective_infinite_reverse(
                    std::f32::consts::FRAC_PI_2,
                    1.0,
                    CUBE_NEAR,
                );
                plan.draws.push(CubeDraw {
                    cube: i,
                    face,
                    tile: slot.tile,
                    center: volume.eye(),
                    view_proj: projection * view,
                    view,
                    forward,
                    near: CUBE_NEAR,
                    scale: projection.x_axis.x,
                    reach: (2.0 * (volume.max - volume.min).length()).max(LEAST_FACE_REACH),
                });
            }
            if slot.fresh == 0x3F {
                slot.fresh = 0;
                slot.whole = true;
                plan.finished.push(slot.tile);
            }
            if left == 0 {
                break;
            }
        }
        plan
    }

    /// The table the shading reads: the nearest cubes, each saying if it has been drawn whole.
    pub fn table(&self, image: u32) -> GpuCubeSet {
        let mut set = GpuCubeSet {
            image,
            count: 0,
            pad: [0; 2],
            cubes: [GpuCube::zeroed(); CUBE_LIST],
        };
        let held = self.near.iter().filter_map(|&i| Some((i, self.slots[i]?)));
        for (i, slot) in held.take(CUBE_LIST) {
            let v = &self.volumes[i];
            set.cubes[set.count as usize] = GpuCube {
                center: v
                    .eye()
                    .extend((slot.shown as f32 / FADE_IN_FRAMES as f32).min(1.0))
                    .to_array(),
                // The box's axis rides in the two spare floats (`cube_turned`).
                min: v.min.extend(v.axis.x).to_array(),
                max: v.max.extend(v.axis.y).to_array(),
                tile: [
                    slot.tile[0],
                    slot.tile[1],
                    u32::from(slot.whole),
                    u32::from(!self.street[i]),
                ],
            };
            set.count += 1;
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(x: f32) -> CubeVolume {
        CubeVolume::aligned(
            Vec3::new(x, 1.5, 0.0),
            Vec3::new(x - 3.0, 0.0, -3.0),
            Vec3::new(x + 3.0, 3.0, 3.0),
        )
    }

    /// A room 4 m by 2 m standing at 45 degrees round (10, 20), from 0 to 2.5 m: its long side
    /// runs along (1, 1) on the ground.
    fn turned_room() -> CubeVolume {
        let (along, across) = (
            Vec2::new(1.0, 1.0).normalize(),
            Vec2::new(-1.0, 1.0).normalize(),
        );
        let middle = Vec2::new(10.0, 20.0);
        let corner = |a: f32, b: f32| middle + along * a + across * b;
        CubeVolume::of_room(
            [
                corner(-2.0, -1.0),
                corner(2.0, -1.0),
                corner(2.0, 1.0),
                corner(-2.0, 1.0),
            ],
            0.0,
            2.5,
        )
    }

    #[test]
    fn a_rooms_box_turns_with_its_room() {
        let v = turned_room();
        assert!((v.axis - Vec2::new(1.0, 1.0).normalize()).length() < 1e-5);
        assert!((v.center - Vec3::new(10.0, 1.25, 20.0)).length() < 1e-4);
        // As wide and as deep as the room, not as its outline along the scene's axes (4.2 m a side).
        let size = v.max - v.min;
        assert!(
            (size - Vec3::new(4.0, 2.5, 2.0)).length() < 1e-4,
            "{size:?}"
        );
        // Its middle is in it, and its corners are on it.
        assert!(v.distance(v.center) == 0.0);
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let corner = Vec3::new(10.0 + s * 3.0, 1.0, 20.0 + s);
        assert!(v.distance(corner) < 1e-4);
        // A point 0.3 m outside its long wall is 0.3 m from it, where the outline along the
        // scene's axes held it a metre inside.
        let outside = Vec3::new(10.0 - s * 1.3, 1.0, 20.0 + s * 1.3);
        assert!(
            (v.distance(outside) - 0.3).abs() < 1e-4,
            "{}",
            v.distance(outside)
        );
        // Turning keeps heights, and a box along the scene's axes is left as it was.
        assert_eq!(v.turned(Vec3::new(0.0, 7.0, 0.0)), Vec3::new(0.0, 7.0, 0.0));
        let p = Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(room(0.0).turned(p), p);
    }

    #[test]
    fn the_table_carries_a_boxs_axis() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![turned_room()]);
        // From inside the room, with the street's cube made where the camera stands.
        c.plan(Vec3::new(10.0, 1.0, 20.0), Vec3::Y, &[], 6, true);
        let set = c.table(0);
        assert_eq!(set.count, 2, "the room, and the street where it stands");
        let s = std::f32::consts::FRAC_1_SQRT_2;
        // The room comes first (both hold the camera), the street's cube along the scene's axes.
        let (room, street) = (set.cubes[0], set.cubes[1]);
        assert!((room.min[3] - s).abs() < 1e-5 && (room.max[3] - s).abs() < 1e-5);
        assert_eq!((street.min[3], street.max[3]), (1.0, 0.0));
    }

    /// Frames pass, with nothing drawn: up to the last before a waiting round may begin.
    fn settle(c: &mut CubeSet, sun: Vec3) {
        for _ in 0..ROUND_APART {
            assert!(c.plan(Vec3::ZERO, sun, &[], 0, false).draws.is_empty());
        }
    }

    #[test]
    fn six_faces_make_a_cube_whole() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        let plan = c.plan(Vec3::ZERO, Vec3::Y, &[], 4, false);
        assert_eq!(plan.draws.len(), 4);
        assert!(plan.finished.is_empty());
        assert_eq!(c.table(7).cubes[0].tile[2], 0, "not read until whole");
        let plan = c.plan(Vec3::ZERO, Vec3::Y, &[], 4, false);
        assert_eq!(plan.draws.len(), 2);
        assert_eq!(plan.finished.len(), 1);
        let set = c.table(7);
        assert_eq!((set.image, set.count, set.cubes[0].tile[2]), (7, 1, 1));
    }

    #[test]
    fn a_whole_cube_is_kept() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        assert!(c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false).draws.is_empty());
    }

    #[test]
    fn the_nearest_go_first() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(100.0), room(0.0)]);
        let plan = c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        assert!(plan.draws.iter().all(|d| d.cube == 1));
    }

    #[test]
    fn what_changes_inside_draws_it_again() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        let far = [(Vec3::new(50.0, 0.0, 0.0), 1.0)];
        assert!(c.plan(Vec3::ZERO, Vec3::Y, &far, 6, false).draws.is_empty());
        let near = [(Vec3::new(1.0, 1.0, 0.0), 0.5)];
        assert!(
            c.plan(Vec3::ZERO, Vec3::Y, &near, 6, false)
                .draws
                .is_empty(),
            "not at once"
        );
        settle(&mut c, Vec3::Y);
        assert_eq!(c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false).draws.len(), 6);
    }

    #[test]
    fn what_keeps_changing_does_not_stop_a_cube_from_being_whole() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        let near = [(Vec3::new(1.0, 1.0, 0.0), 0.5)];
        for _ in 0..6 {
            c.plan(Vec3::ZERO, Vec3::Y, &near, 1, false);
        }
        assert_eq!(
            c.table(0).cubes[0].tile[2],
            1,
            "six faces, one a frame, whatever changed"
        );
    }

    #[test]
    fn a_small_turn_of_the_sun_is_let_be_and_a_large_one_is_not() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        let little = Vec3::new(0.05, 1.0, 0.0).normalize();
        assert!(c.plan(Vec3::ZERO, little, &[], 6, false).draws.is_empty());
        let turned = Vec3::new(0.3, 1.0, 0.0).normalize();
        c.plan(Vec3::ZERO, turned, &[], 6, false);
        settle(&mut c, turned);
        assert_eq!(c.plan(Vec3::ZERO, turned, &[], 6, false).draws.len(), 6);
    }

    #[test]
    fn a_redrawn_cube_stays_readable() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        c.invalidate();
        c.plan(Vec3::ZERO, Vec3::Y, &[], 2, false);
        assert_eq!(
            c.table(0).cubes[0].tile[2],
            1,
            "what it held stays until the new one is whole"
        );
    }

    #[test]
    fn more_cubes_than_tiles_keep_the_nearest() {
        let mut c = CubeSet::new();
        c.set_volumes(
            (0..CUBE_CAPACITY + 10)
                .map(|i| room(i as f32 * 10.0))
                .collect(),
        );
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6 * (CUBE_CAPACITY + 10), false);
        assert_eq!(
            c.slots.iter().flatten().count(),
            CUBE_CAPACITY,
            "every tile in use"
        );
        assert!(c.slots[CUBE_CAPACITY + 9].is_none());
        // Further along, the far ones take the tiles of those left behind.
        let far = Vec3::new((CUBE_CAPACITY + 9) as f32 * 10.0, 0.0, 0.0);
        c.plan(far, Vec3::Y, &[], 6 * (CUBE_CAPACITY + 10), false);
        assert!(c.slots[CUBE_CAPACITY + 9].is_some());
        assert!(c.slots[0].is_none());
    }

    #[test]
    fn with_nothing_else_to_light_it_a_cube_is_drawn_over_again() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        let mut finished = 0;
        for _ in 0..12 {
            finished += c.plan(Vec3::ZERO, Vec3::Y, &[], 6, true).finished.len();
        }
        assert_eq!(
            finished,
            2 * (1 + BOUNCE_ROUNDS as usize),
            "the room, and the street where it stands"
        );
    }

    #[test]
    fn a_street_cube_is_made_where_the_camera_goes() {
        let mut c = CubeSet::new();
        c.set_volumes(Vec::new());
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, true);
        assert_eq!(c.len(), 1, "where it stands");
        c.plan(Vec3::new(10.0, 0.0, 0.0), Vec3::Y, &[], 6, true);
        assert_eq!(c.len(), 1, "still near");
        c.plan(Vec3::new(40.0, 0.0, 0.0), Vec3::Y, &[], 6, true);
        assert_eq!(c.len(), 2, "far enough");
        c.plan(Vec3::new(80.0, 0.0, 0.0), Vec3::Y, &[], 6, false);
        assert_eq!(c.len(), 2, "none without the need");
    }

    #[test]
    fn street_cubes_are_kept_to_a_number_and_a_room_stays() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        for i in 0..200 {
            c.plan(Vec3::new(i as f32 * 40.0, 0.0, 0.0), Vec3::Y, &[], 0, true);
        }
        assert_eq!(c.len(), 1 + MOST_STREET_CUBES);
        assert!(!c.street[0], "the room is not one of them");
    }

    #[test]
    fn a_street_cube_says_so_to_the_shading() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        c.plan(Vec3::new(8.0, 1.0, 0.0), Vec3::Y, &[], 12, true);
        let set = c.table(0);
        let kinds: Vec<u32> = (0..set.count as usize)
            .map(|i| set.cubes[i].tile[3])
            .collect();
        assert!(kinds.contains(&1) && kinds.contains(&0), "{kinds:?}");
    }

    #[test]
    fn a_cube_fades_in_once_whole() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        assert_eq!(
            c.table(0).cubes[0].center[3],
            0.0,
            "whole this frame, not yet shown"
        );
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        let first = c.table(0).cubes[0].center[3];
        assert!(first > 0.0 && first < 0.1, "{first}");
        for _ in 1..FADE_IN_FRAMES {
            c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        }
        assert_eq!(c.table(0).cubes[0].center[3], 1.0);
    }

    #[test]
    fn a_cube_past_the_reach_waits() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(500.0)]);
        assert!(c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false).draws.is_empty());
        let near = Vec3::new(480.0, 0.0, 0.0);
        assert_eq!(c.plan(near, Vec3::Y, &[], 6, false).draws.len(), 6);
    }

    #[test]
    fn a_face_sees_past_its_walls() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![CubeVolume::aligned(
            Vec3::ZERO,
            Vec3::splat(-100.0),
            Vec3::splat(100.0),
        )]);
        let plan = c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        assert!(plan.draws[0].reach > 300.0);
    }

    #[test]
    fn a_face_looks_where_its_table_says() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        let plan = c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        let plus_x = plan.draws.iter().find(|d| d.face == 0).unwrap();
        let clip = plus_x.view_proj * glam::Vec4::new(5.0, 0.0, 0.0, 1.0);
        assert!((clip.w - 5.0).abs() < 1e-3, "{clip:?}");
        assert!(clip.x.abs() < 1e-3 && clip.y.abs() < 1e-3);
        assert!(clip.z > 0.0, "reversed-Z: near over distance");
    }

    #[test]
    fn the_shading_list_is_nearest_first() {
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(100.0), room(0.0)]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 12, false);
        assert!(c.table(0).cubes[0].center[0].abs() < 0.1);
    }
}
