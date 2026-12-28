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
/// Rounds a new cube is drawn after its first, each lit by the ambient of the one before. The
/// second and the third add a bounce each, and the third measures what a bounce keeps of the one
/// before and sums the bounces to come ([`CubeRound::Summed`]); the fourth is drawn under that
/// sum, so its faces hold the light the room settles at (#416: the rounds added one bounce each
/// and no more, and a pale room keeps four fifths of its light at each, so it stood at half its
/// light).
const BOUNCE_ROUNDS: u8 = 3;
/// How near each other on the ground two rooms on one storey light each other, metres: through
/// the doorway between them, or as two parts of one open room.
const NEIGHBOUR_REACH: f32 = 1.0;
/// How much of their heights two volumes share to stand on one storey, metres.
const NEIGHBOUR_STOREY: f32 = 0.5;
/// The most cubes the atlas holds.
pub const CUBE_CAPACITY: usize = (CUBE_TILES * CUBE_TILES) as usize;
/// The most cubes the shading looks through (`CubeSet` in `meshlet.slang`).
pub const CUBE_LIST: usize = 32;
/// Cells a side of the shading's grid over the listed cubes ([`GpuCubeSet::cells`]).
pub const CUBE_GRID: usize = 64;
/// The most cubes a grid cell names; past it a point there looks through the whole list.
const CUBE_CELL_MOST: usize = 8;
/// How far the shading reads a cube beyond its walls, metres (`CUBE_PAST_ITS_WALLS` in
/// `reflection_cubes.slang`): what its grid cells cover round its box.
const CUBE_PAST_ITS_WALLS: f32 = 1.0;
/// The most openings a cube keeps for its room ([`CubeVolume::portals`]): [`CUBE_STANDING`] of
/// them light it from where they are, those that bring the most light as the cube measures it at
/// each round (`cube_diffuse_main`, #466); the others' light is in the cube's even light.
pub const CUBE_PORTALS: usize = 8;
/// How many of a room's openings light it from where they are (`CUBE_STANDING` in
/// `reflection_pyramid.slang`). Until #466 a room kept this many, its largest: a hall's doorways
/// are all of one size, and which four it kept was the order they came in.
pub const CUBE_STANDING: usize = 4;
/// The flat patches of light a cube's record holds (`Cube::patches` in `reflection_cubes.slang`):
/// its openings, and the sun's patch on the floor inside each.
pub const CUBE_PATCHES: usize = 2 * CUBE_PORTALS;
/// [`GpuCube::patches`]: an opening of the room's.
pub const CUBE_PATCH_OPENING: f32 = 1.0;
/// [`GpuCube::patches`]: an opening of the room's that leads outdoors (#460). The sky the cube
/// sees through it is held to the mean of the sky over the half-space it faces
/// (`cube_diffuse_main`).
pub const CUBE_PATCH_OUTDOORS: f32 = 1.5;
/// [`GpuCube::patches`]: an opening a curtain is drawn across ([`CubePortal::shut`], #469): no
/// sky is held through it and no sun's patch laid inside it. Where its room's cube stops is the
/// outlines' ([`CUBE_OUTLINE_SHUT`]).
pub const CUBE_PATCH_SHUT: f32 = 1.25;
/// The most openings a room's cube says the outlines of ([`CubeVolume::outlines`],
/// `CUBE_OUTLINES` in `reflection_cubes.slang`): past its box the cube lights what stands in one
/// of them and nothing else (#471). The village's rooms have twelve at most.
pub const CUBE_OUTLINES: usize = 16;
/// [`GpuCubeSet::outlines`]: an opening of the room's.
pub const CUBE_OUTLINE_OPEN: f32 = 1.0;
/// [`GpuCubeSet::outlines`]: an opening a curtain is drawn across ([`CubePortal::shut`]). The
/// room's cube lights nothing on the street's side of it (`cube_reaches_out`, #469).
pub const CUBE_OUTLINE_SHUT: f32 = 2.0;
/// [`GpuCubeSet::outlines`], added to a room's first: the room has more openings than
/// [`CUBE_OUTLINES`], and its cube reaches past its walls all round, as every cube did before
/// #471.
pub const CUBE_OUTLINE_MORE: f32 = 4.0;
/// [`GpuCube::tile`]'s third word, its first bit: the cube has been drawn whole.
pub const CUBE_WHOLE: u32 = 1;
/// [`GpuCube::tile`]'s third word, from this bit on: its room's outer walls
/// ([`CubeVolume::outer`]), a bit a side.
pub const CUBE_OUTER_SHIFT: u32 = 4;
/// How far past a side of a room's box the space is looked at to tell an outer wall, metres
/// ([`CubeVolume::with_outer_walls`]): past a wall thinner than the half metre round a box that
/// still counts as its room for the lamps (`LAMP_ROOM_MARGIN` in `meshlet.slang`).
const OUTER_WALL_PAST: f32 = 0.6;
/// How far from an opening's plane a pane of its glass stands at most, metres, and how far past
/// its sides ([`CubePortal::holds`]).
const PANE_REACH: f32 = 0.1;
const PANE_PAST_SIDES: f32 = 0.05;
/// [`GpuCube::patches`]: the sun's patch on the floor inside an opening, and that opening's place
/// among the patches added.
pub const CUBE_PATCH_SUN: f32 = 2.0;
/// The lowest the sun stands for its patch inside an opening to count, the sine of its height: under
/// it the patch runs the length of the room and up its far wall.
const SUN_PATCH_LEAST_HEIGHT: f32 = 0.17;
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
/// How far outside a room's opening the street's cube is made for a camera in that room, metres:
/// clear of the wall, by the door or under the window.
const STREET_OUTSIDE: f32 = 1.5;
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

/// An opening in a room's walls that its cube lights the room through (#417): an upright
/// rectangle where the light comes in. A window's or an outside door's outer face, a doorway's far
/// side. A cube sees its room from its middle and gave every wall the share of the daylight it saw
/// from there; the daylight lands on what stands by the opening, and the wall beside an open
/// front door was fourteen times darker than a path tracer's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CubePortal {
    /// Its middle, in the scene frame.
    pub center: Vec3,
    /// The way in, a unit (x, z) on the ground: the rectangle stands across it.
    pub inward: Vec2,
    /// Its half width along the wall and its half height, metres. Zero: no opening.
    pub half: Vec2,
    /// How far it stands back from the room, metres: the depth of its recess, or the thickness of
    /// a doorway's wall. From the side, the hole it leaves in the wall's inner face hides part of
    /// it.
    pub depth: f32,
    /// Whether it leads outdoors (a window, an outside door): the sun may come in through it.
    pub outside: bool,
    /// Whether a curtain is drawn across it (D-080 step 2): the room's light does not pass, and
    /// what stands on the street's side of it (the window's frame, its outer reveal, the bush
    /// before it) takes none of the room's cube (#469). No sun comes in through it.
    pub shut: bool,
}

/// A flat patch a cube lights its room from, as its record holds it: an opening, or the sun's
/// patch on the floor inside one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LightPatch {
    /// Its middle, in the scene frame.
    center: Vec3,
    /// Its two half sides. It lights the side `v` crossed with `u` looks to.
    u: Vec3,
    v: Vec3,
    /// An opening's depth in its wall.
    depth: f32,
    /// [`CUBE_PATCH_OPENING`], [`CUBE_PATCH_OUTDOORS`], [`CUBE_PATCH_SHUT`] or
    /// [`CUBE_PATCH_SUN`].
    kind: f32,
}

impl CubePortal {
    /// Whether `p` (the scene frame) lies in the opening: within a pane's reach of its plane, on
    /// either side, and inside its outline. A corner of the glass that closes it does.
    pub fn holds(&self, p: Vec3) -> bool {
        let off = p - self.center;
        let inward = Vec3::new(self.inward.x, 0.0, self.inward.y);
        let along = Vec3::new(-self.inward.y, 0.0, self.inward.x);
        self.half.min_element() > 0.0
            && off.dot(inward).abs() < PANE_REACH
            && off.dot(along).abs() <= self.half.x + PANE_PAST_SIDES
            && off.y.abs() <= self.half.y + PANE_PAST_SIDES
    }

    /// The opening as a patch that lights the room's side.
    fn patch(&self) -> LightPatch {
        LightPatch {
            center: self.center,
            u: Vec3::new(-self.inward.y, 0.0, self.inward.x) * self.half.x,
            v: Vec3::Y * self.half.y,
            depth: self.depth,
            kind: if self.shut {
                CUBE_PATCH_SHUT
            } else if self.outside {
                CUBE_PATCH_OUTDOORS
            } else {
                CUBE_PATCH_OPENING
            },
        }
    }
}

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
    /// The openings its room is lit through ([`CubeVolume::lit_through`]); none by default.
    pub portals: [CubePortal; CUBE_PORTALS],
    /// Every opening of its room, the largest first, up to [`CUBE_OUTLINES`]
    /// ([`CubeVolume::lit_through`]): where its cube lights past its box (#471). None by default:
    /// a cube whose room's openings are not said reaches past its walls all round.
    pub outlines: [CubePortal; CUBE_OUTLINES],
    /// Whether its room has more openings than `outlines` holds.
    pub more_openings: bool,
    /// Which sides of its box are outer walls of its house ([`CubeVolume::with_outer_walls`]):
    /// -x, +x, -z and +z of its own frame. The outer face of such a wall is the outside's, and
    /// takes the street's lamps where there are no probes (`cube_in_room`, #472). None by
    /// default.
    pub outer: [bool; 4],
    /// Its room's region (D-068, [`CubeVolume::in_region`]), whose lamps light a point in its box
    /// without probes (#427); `u32::MAX`: not known.
    pub region: u32,
}

impl CubeVolume {
    /// A box along the scene's axes, from `min` to `max`, its faces drawn from `center`.
    pub fn aligned(center: Vec3, min: Vec3, max: Vec3) -> Self {
        Self {
            center,
            min,
            max,
            axis: Vec2::X,
            portals: [CubePortal::default(); CUBE_PORTALS],
            outlines: [CubePortal::default(); CUBE_OUTLINES],
            more_openings: false,
            outer: [false; 4],
            region: u32::MAX,
        }
    }

    /// The volume with `portals` as the openings its room is lit through: the largest
    /// [`CUBE_PORTALS`] of them.
    /// The volume of the room of region `region` (D-068): a point in its box takes that room's
    /// lamps where there are no probes (#427).
    pub fn in_region(mut self, region: u32) -> Self {
        self.region = region;
        self
    }

    /// The volume knowing which sides of its box are outer walls of its house (#472): a side
    /// is one when most of three points [`OUTER_WALL_PAST`] past it, at mid height, stand in no
    /// house's body (`in_a_body`, of a point of the scene frame). A room that stands in no body
    /// itself says none: nothing tells its walls' other side from a room no box holds.
    pub fn with_outer_walls(mut self, in_a_body: impl Fn(Vec3) -> bool) -> Self {
        self.outer = [false; 4];
        let middle = (self.min + self.max) * 0.5;
        if !in_a_body(self.scene(middle)) {
            return self;
        }
        let size = self.max - self.min;
        for side in 0..4 {
            let low = side % 2 == 0;
            let past = if low {
                -OUTER_WALL_PAST
            } else {
                OUTER_WALL_PAST
            };
            let outside = [0.25, 0.5, 0.75]
                .into_iter()
                .filter(|t| {
                    let p = if side < 2 {
                        let x = if low { self.min.x } else { self.max.x };
                        Vec3::new(x + past, middle.y, self.min.z + size.z * t)
                    } else {
                        let z = if low { self.min.z } else { self.max.z };
                        Vec3::new(self.min.x + size.x * t, middle.y, z + past)
                    };
                    !in_a_body(self.scene(p))
                })
                .count();
            self.outer[side] = outside >= 2;
        }
        self
    }

    /// The volume lit through `portals`, its room's openings (#417).
    pub fn lit_through(mut self, mut portals: Vec<CubePortal>) -> Self {
        portals.retain(|p| p.half.min_element() > 0.0);
        portals.sort_by(|a, b| (b.half.x * b.half.y).total_cmp(&(a.half.x * a.half.y)));
        self.portals = [CubePortal::default(); CUBE_PORTALS];
        self.outlines = [CubePortal::default(); CUBE_OUTLINES];
        self.more_openings = portals.len() > CUBE_OUTLINES;
        for (slot, portal) in self.outlines.iter_mut().zip(&portals) {
            *slot = *portal;
        }
        for (slot, portal) in self.portals.iter_mut().zip(portals) {
            *slot = portal;
        }
        self
    }

    /// The opening a prism of the room's walls is (a window's recess, a doorway: its outline
    /// `corners`, x and z of the scene frame in order round it, from `floor` to `ceiling`): the
    /// side of the outline furthest from this volume, where the light comes in, looking back at
    /// the volume. None for an outline with no such side.
    pub fn portal_of(&self, corners: [Vec2; 4], floor: f32, ceiling: f32) -> Option<CubePortal> {
        let middle = self.scene((self.min + self.max) * 0.5);
        let middle = Vec2::new(middle.x, middle.z);
        let (k, _) = (0..4)
            .map(|k| {
                let mid = (corners[k] + corners[(k + 1) % 4]) * 0.5;
                (k, self.ground_distance(Vec3::new(mid.x, 0.0, mid.y)))
            })
            .max_by(|x, y| x.1.total_cmp(&y.1))?;
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let along = (b - a).try_normalize()?;
        let mid = (a + b) * 0.5;
        // The side across from it is the hole in the wall's inner face.
        let near = (corners[(k + 2) % 4] + corners[(k + 3) % 4]) * 0.5;
        let across = Vec2::new(-along.y, along.x);
        let inward = if across.dot(middle - mid) < 0.0 {
            -across
        } else {
            across
        };
        let half = Vec2::new((b - a).length() * 0.5, (ceiling - floor) * 0.5);
        (half.min_element() > 0.0).then_some(CubePortal {
            center: Vec3::new(mid.x, (floor + ceiling) * 0.5, mid.y),
            inward,
            half,
            depth: (near - mid).dot(inward).max(0.0),
            outside: false,
            shut: false,
        })
    }

    /// The sun's patch on this volume's floor inside `portal` (#417), `sun` the direction to it:
    /// the opening carried down along the sun's rays, a slanted rectangle that lights upwards.
    /// None where the opening does not lead outdoors, the sun does not come in through it or
    /// stands too low, or the patch's middle falls past the room. Whether the sun does reach the
    /// floor there (a tree, the house across the street) is for the cube to see: a patch in the
    /// shade is dark, and lights nothing.
    fn sun_patch(&self, portal: &CubePortal, sun: Vec3) -> Option<LightPatch> {
        let inward = Vec3::new(portal.inward.x, 0.0, portal.inward.y);
        if !portal.outside
            || portal.shut
            || sun.y < SUN_PATCH_LEAST_HEIGHT
            || sun.dot(inward) > -0.05
        {
            return None;
        }
        let down = (portal.center.y - self.min.y) / sun.y;
        let center = portal.center - sun * down;
        if self.ground_distance(center) > 0.0 {
            return None;
        }
        let u = Vec3::new(-portal.inward.y, 0.0, portal.inward.x) * portal.half.x;
        let v = Vec3::new(-sun.x, 0.0, -sun.z) * (portal.half.y / sun.y);
        // Its lit side is the floor's upper one.
        let u = if v.cross(u).y < 0.0 { -u } else { u };
        Some(LightPatch {
            center,
            u,
            v,
            depth: 0.0,
            kind: CUBE_PATCH_SUN,
        })
    }

    /// How far `point` of the scene frame is from the volume on the ground, its height left out.
    pub fn ground_distance(&self, point: Vec3) -> f32 {
        let p = self.turned(point);
        let out = (self.min - p).max(p - self.max).max(Vec3::ZERO);
        Vec2::new(out.x, out.z).length()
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
            portals: [CubePortal::default(); CUBE_PORTALS],
            outlines: [CubePortal::default(); CUBE_OUTLINES],
            more_openings: false,
            outer: [false; 4],
            region: u32::MAX,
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
    /// [`CubeVolume::turned`] undone: a point of the volume's own frame in the scene's.
    fn scene(&self, point: Vec3) -> Vec3 {
        Vec3::new(
            point.x * self.axis.x - point.z * self.axis.y,
            point.y,
            point.z * self.axis.x + point.x * self.axis.y,
        )
    }

    /// Whether `other` stands beside this volume on its storey: near enough on the ground for
    /// light to pass from one to the other, and sharing enough of their heights.
    fn beside(&self, other: &CubeVolume) -> bool {
        let shared = self.max.y.min(other.max.y) - self.min.y.max(other.min.y);
        shared >= NEIGHBOUR_STOREY && (self.reaches(other) || other.reaches(self))
    }

    /// Whether a corner of this volume's floor, the middle of a side or its middle lies within
    /// [`NEIGHBOUR_REACH`] of `other` on the ground.
    fn reaches(&self, other: &CubeVolume) -> bool {
        let middle = (self.min + self.max) * 0.5;
        [self.min.x, middle.x, self.max.x].iter().any(|&x| {
            [self.min.z, middle.z, self.max.z].iter().any(|&z| {
                other.ground_distance(self.scene(Vec3::new(x, 0.0, z))) <= NEIGHBOUR_REACH
            })
        })
    }

    /// A point just outside the room's largest opening that leads outdoors, at the opening's
    /// height: where the street's cube is made for a camera in the room. None for a room with no
    /// such opening.
    fn way_out(&self) -> Option<Vec3> {
        self.portals
            .iter()
            .find(|p| p.outside && p.half.min_element() > 0.0)
            .map(|p| p.center - Vec3::new(p.inward.x, 0.0, p.inward.y) * STREET_OUTSIDE)
    }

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
    /// Cubes the shading looks through: the nearest, up to [`CUBE_LIST`].
    pub count: u32,
    /// Cubes that follow in all: those past `count` hold a tile too, further off, and the pass
    /// that settles a finished cube's light finds its record among them (`cube_diffuse_main`).
    pub total: u32,
    /// Keeps what follows on 16 bytes.
    pub pad: u32,
    /// The cubes that hold a tile, the nearest first.
    pub cubes: [GpuCube; CUBE_CAPACITY],
    /// The flat patches each cube lights its room from, [`CUBE_PATCHES`] a cube in the cubes'
    /// order (its openings, [`CubePortal`], then the sun's patches inside them), four records
    /// each: the middle and what it is ([`CUBE_PATCH_OPENING`], [`CUBE_PATCH_OUTDOORS`] or
    /// [`CUBE_PATCH_SHUT`];
    /// [`CUBE_PATCH_SUN`] and its
    /// opening's place; 0: none, and none after it); the way its first side runs and that side's
    /// half length; its second side's; the way it lights and an opening's depth. Beside the
    /// cubes: a pixel copies the record of every cube it looks through.
    pub patches: [[f32; 4]; 4 * CUBE_PATCHES * CUBE_CAPACITY],
    /// The grid over the listed cubes' footprints (their boxes and the metre the shading reads
    /// past their walls), [`CUBE_GRID`] cells a side: its first cell's corner (x, z), 1 / a cell's
    /// side, and 1 where it is laid (0: a point looks through the whole list).
    pub grid: [f32; 4],
    /// Where the camera stood (xyz) and how near it every room's cube is listed (w): a point
    /// nearer than that stands in a room only if a listed room's box holds it (#427). Past the
    /// first room left out of the list, or a room still waiting for its tile, nothing is known.
    pub reach: [f32; 4],
    /// Per cell, two words: the listed cubes whose footprint reaches it, a byte each in the list's
    /// order, 0xFF after the last; a first byte of 0xFE, more than [`CUBE_CELL_MOST`] (the whole
    /// list). A point in the room it stands in loops over a cube or two, not the 32 nearest: in a
    /// village room at 1600 x 900 the 24 furthest cost the resolve 0.8 ms and lit nothing there.
    pub cells: [[u32; 4]; CUBE_GRID * CUBE_GRID / 2],
    /// Every opening of each listed cube's room ([`CubeVolume::outlines`]), [`CUBE_OUTLINES`] a
    /// cube in the list's order, two records each: its middle and what it is
    /// ([`CUBE_OUTLINE_OPEN`] or [`CUBE_OUTLINE_SHUT`], a room's first with
    /// [`CUBE_OUTLINE_MORE`] added; 0: none, and none after it); the way in (x, z), its half
    /// width and its half height. Past its box a room's cube lights what stands in one of them
    /// (`cube_reaches_out`, #471).
    pub outlines: [[f32; 4]; 2 * CUBE_OUTLINES * CUBE_LIST],
}

impl GpuCubeSet {
    /// Cube `cube`'s patches' records.
    pub fn patches_of(&self, cube: usize) -> &[[f32; 4]] {
        &self.patches[4 * CUBE_PATCHES * cube..4 * CUBE_PATCHES * (cube + 1)]
    }

    /// Listed cube `cube`'s room's openings' outlines, two records each.
    pub fn outlines_of(&self, cube: usize) -> &[[f32; 4]] {
        &self.outlines[2 * CUBE_OUTLINES * cube..2 * CUBE_OUTLINES * (cube + 1)]
    }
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

/// How a finished round's diffuse light is settled (`cube_diffuse_main`). The round's faces were
/// lit by the diffuse light the round before left.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CubeRound {
    /// As its faces give it: a cube's first round, which nothing of its own lights, and every
    /// round of a cube something else lights (the probes).
    Plain = 0,
    /// Lit by its first round's light alone: what the round adds over it is the first bounce,
    /// kept as it is, its size noted.
    Bounce = 1,
    /// Lit by that: what the round adds is the second bounce. What it is of the first is the
    /// room's gain, and the bounces to come are summed from it.
    Summed = 2,
    /// Lit by a light already settled: what changed since is summed through the gain kept.
    Later = 3,
}

/// A tile whose six faces are new.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CubeFinished {
    /// The tile, in tiles.
    pub tile: [u32; 2],
    /// How its diffuse light is to be settled.
    pub round: CubeRound,
}

/// A frame's work on the cubes.
#[derive(Clone, Debug, Default)]
pub struct CubePlan {
    /// The faces to draw.
    pub draws: Vec<CubeDraw>,
    /// Tiles whose six faces are new: their mips are to be made after the draws.
    pub finished: Vec<CubeFinished>,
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
    /// Rounds drawn to the end, up to 255: which a round is ([`CubeRound`]).
    rounds: u8,
    /// Whether its first rounds are over: its light has settled.
    settled: bool,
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
    /// Where the camera stood for the frame's order.
    camera: Vec3,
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
    ///
    /// From inside a room it is made outside the room's largest opening that leads outdoors
    /// (#418). A cube made in the room sees the room's walls, and it stood for the garden outside
    /// too (its volume reaches 40 m): the plants there took its dim light, and a tree seen
    /// through a door or a window was a third of a path tracer's, grey-blue. Made by the door or
    /// under the window, it holds what the room looks out on. A room with no way out has none:
    /// its own cube stands for it.
    fn place_street_cube(&mut self, camera: Vec3) {
        let camera = {
            let mut rooms = self
                .volumes
                .iter()
                .zip(&self.street)
                .filter(|(_, street)| !**street)
                .map(|(v, _)| v);
            match rooms.clone().find(|v| v.distance(camera) <= 0.0) {
                Some(room) => match room.way_out() {
                    Some(out) if rooms.all(|v| v.distance(out) > 0.0) => out,
                    _ => return,
                },
                None => camera,
            }
        };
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
                    rounds: 0,
                    settled: false,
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
        self.camera = camera;
        let mut plan = CubePlan::default();
        let mut settled = Vec::new();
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
                let round = match (bounced, slot.rounds) {
                    (false, _) | (true, 0) => CubeRound::Plain,
                    (true, 1) => CubeRound::Bounce,
                    (true, 2) => CubeRound::Summed,
                    (true, _) => CubeRound::Later,
                };
                slot.rounds = slot.rounds.saturating_add(1);
                plan.finished.push(CubeFinished {
                    tile: slot.tile,
                    round,
                });
                if bounced && !slot.settled && slot.bounces == 0 {
                    slot.settled = true;
                    settled.push(i);
                }
            }
            if left == 0 {
                break;
            }
        }
        // A room whose light has just settled: the rooms beside it that settled before it drew
        // it dark, or half lit, through the doorway between them (the nearest are drawn first, so
        // a hall off the camera's room was dark in that room's cube for good). Each is drawn once
        // more, when its turn comes.
        for i in settled {
            if self.street[i] {
                continue;
            }
            for j in 0..self.volumes.len() {
                if j == i || self.street[j] || !self.volumes[i].beside(&self.volumes[j]) {
                    continue;
                }
                if let Some(other) = self.slots[j].as_mut().filter(|other| other.settled) {
                    other.again = true;
                }
            }
        }
        plan
    }

    /// The table the shading reads: the nearest cubes, each saying if it has been drawn whole.
    pub fn table(&self, image: u32) -> GpuCubeSet {
        self.table_of(image, CUBE_PORTALS)
    }

    /// [`Self::table`] with each room's `openings` largest openings alone: [`CUBE_STANDING`] gives
    /// a room the four it had before #466, which then all stand.
    pub fn table_of(&self, image: u32, openings: usize) -> GpuCubeSet {
        let mut set = GpuCubeSet {
            image,
            count: 0,
            total: 0,
            pad: 0,
            cubes: [GpuCube::zeroed(); CUBE_CAPACITY],
            patches: [[0.0; 4]; 4 * CUBE_PATCHES * CUBE_CAPACITY],
            grid: [0.0; 4],
            reach: [0.0; 4],
            cells: [[u32::MAX; 4]; CUBE_GRID * CUBE_GRID / 2],
            outlines: [[0.0; 4]; 2 * CUBE_OUTLINES * CUBE_LIST],
        };
        let mut listed = Vec::with_capacity(CUBE_LIST);
        let held = self.near.iter().filter_map(|&i| Some((i, self.slots[i]?)));
        for (i, slot) in held.take(CUBE_CAPACITY) {
            let v = &self.volumes[i];
            if listed.len() < CUBE_LIST {
                // Its room's openings' outlines, by its place in the list (#471).
                let first = 2 * CUBE_OUTLINES * listed.len();
                let said = v.outlines.iter().filter(|p| p.half.min_element() > 0.0);
                for (k, p) in said.enumerate() {
                    let kind = if p.shut {
                        CUBE_OUTLINE_SHUT
                    } else {
                        CUBE_OUTLINE_OPEN
                    };
                    let more = if k == 0 && v.more_openings {
                        CUBE_OUTLINE_MORE
                    } else {
                        0.0
                    };
                    set.outlines[first + 2 * k] = p.center.extend(kind + more).to_array();
                    set.outlines[first + 2 * k + 1] = [p.inward.x, p.inward.y, p.half.x, p.half.y];
                }
                listed.push(v);
            }
            // Its openings, then the sun's patch inside each, under the sun it was last drawn
            // under: the light kept for a patch is what the cube saw there.
            let openings = v
                .portals
                .iter()
                .filter(|p| p.half.min_element() > 0.0)
                .take(openings);
            let sunlit = openings.clone().enumerate().filter_map(|(k, p)| {
                let patch = v.sun_patch(p, slot.sun)?;
                Some(LightPatch {
                    kind: CUBE_PATCH_SUN + k as f32,
                    ..patch
                })
            });
            let first = 4 * CUBE_PATCHES * set.total as usize;
            for (k, p) in openings.map(CubePortal::patch).chain(sunlit).enumerate() {
                let (half_u, half_v) = (p.u.length(), p.v.length());
                let at = first + 4 * k;
                set.patches[at] = p.center.extend(p.kind).to_array();
                set.patches[at + 1] = (p.u / half_u).extend(half_u).to_array();
                set.patches[at + 2] = (p.v / half_v).extend(half_v).to_array();
                set.patches[at + 3] = p.v.cross(p.u).normalize().extend(p.depth).to_array();
            }
            set.cubes[set.total as usize] = GpuCube {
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
                    // Drawn whole, and its room's outer walls (#472).
                    v.outer.iter().enumerate().fold(
                        u32::from(slot.whole) * CUBE_WHOLE,
                        |bits, (k, outer)| {
                            bits | (u32::from(*outer) << (CUBE_OUTER_SHIFT + k as u32))
                        },
                    ),
                    // 0 a street's, 1 a room of no known region, else its region and 1 (#427).
                    if self.street[i] {
                        0
                    } else if v.region == u32::MAX {
                        1
                    } else {
                        v.region + 1
                    },
                ],
            };
            set.total += 1;
        }
        set.count = set.total.min(CUBE_LIST as u32);
        lay_grid(&mut set, &listed);
        // The nearest room the list leaves out bounds where it tells a room from outside.
        let listed_ids: Vec<usize> = self
            .near
            .iter()
            .copied()
            .filter(|&i| self.slots[i].is_some())
            .take(CUBE_LIST)
            .collect();
        let first_left = self
            .near
            .iter()
            .copied()
            .find(|i| !self.street[*i] && !listed_ids.contains(i))
            .map_or(f32::MAX, |i| self.volumes[i].distance(self.camera));
        set.reach = self.camera.extend(first_left).to_array();
        set
    }
}

/// Where on the ground (x, z) a volume's box and the metre read past its walls stand: the corners
/// of the rectangle round them, in the scene frame.
fn footprint(v: &CubeVolume) -> (Vec2, Vec2) {
    let (lo, hi) = (v.min - CUBE_PAST_ITS_WALLS, v.max + CUBE_PAST_ITS_WALLS);
    let corners = [
        Vec3::new(lo.x, 0.0, lo.z),
        Vec3::new(hi.x, 0.0, lo.z),
        Vec3::new(lo.x, 0.0, hi.z),
        Vec3::new(hi.x, 0.0, hi.z),
    ]
    .map(|c| {
        let p = v.scene(c);
        Vec2::new(p.x, p.z)
    });
    corners.iter().fold(
        (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
        |(a, b), &c| (a.min(c), b.max(c)),
    )
}

/// Lays the shading's grid over the `listed` cubes (the set's first, in its order): each cell
/// names those whose footprint reaches it. A point outside every footprint is in no cube's reach,
/// and the grid spans them all.
fn lay_grid(set: &mut GpuCubeSet, listed: &[&CubeVolume]) {
    if listed.is_empty() {
        return;
    }
    let feet: Vec<(Vec2, Vec2)> = listed.iter().map(|v| footprint(v)).collect();
    let lo = feet.iter().fold(Vec2::splat(f32::MAX), |a, f| a.min(f.0));
    let hi = feet.iter().fold(Vec2::splat(f32::MIN), |a, f| a.max(f.1));
    let cell = (hi - lo).max_element().max(1.0) / CUBE_GRID as f32;
    set.grid = [lo.x, lo.y, 1.0 / cell, 1.0];
    let mut counts = [0u8; CUBE_GRID * CUBE_GRID];
    let index = |p: Vec2| {
        let c = ((p - lo) / cell).floor();
        let at = |v: f32| (v.max(0.0) as usize).min(CUBE_GRID - 1);
        (at(c.x), at(c.y))
    };
    for (i, (a, b)) in feet.iter().enumerate() {
        let (from, to) = (index(*a), index(*b));
        for y in from.1..=to.1 {
            for x in from.0..=to.0 {
                let k = y * CUBE_GRID + x;
                let n = usize::from(counts[k]);
                if n > CUBE_CELL_MOST {
                    continue;
                }
                if n == CUBE_CELL_MOST {
                    // Too many: the whole list there.
                    let first = &mut set.cells[k / 2][2 * (k % 2)];
                    *first = (*first & !0xFF) | 0xFE;
                    counts[k] = u8::MAX;
                    continue;
                }
                let (w, shift) = (2 * k + n / 4, 8 * (n % 4));
                let at = &mut set.cells[w / 4][w % 4];
                *at = (*at & !(0xFF << shift)) | ((i as u32) << shift);
                counts[k] += 1;
            }
        }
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
        // From the street by the room, with the street's cube made where the camera stands.
        c.plan(Vec3::new(10.0, 1.0, 26.0), Vec3::Y, &[], 12, true);
        let set = c.table(0);
        assert_eq!(set.count, 2, "the room, and the street where it stands");
        let s = std::f32::consts::FRAC_1_SQRT_2;
        // The room's box turned, the street's cube along the scene's axes.
        let of_kind = |kind: u32| {
            *set.cubes[..set.count as usize]
                .iter()
                .find(|c| c.tile[3] == kind)
                .expect("a cube of each kind")
        };
        let (room, street) = (of_kind(1), of_kind(0));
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
            1 + BOUNCE_ROUNDS as usize,
            "the room alone: no street cube is made from inside it"
        );
    }

    #[test]
    fn a_new_cubes_third_round_sums_its_bounces() {
        let rounds = |bounced: bool| {
            let mut c = CubeSet::new();
            c.set_volumes(vec![room(0.0)]);
            let mut seen = Vec::new();
            for _ in 0..12 {
                let plan = c.plan(Vec3::ZERO, Vec3::Y, &[], 6, bounced);
                let tile = c.slots[0].unwrap().tile;
                seen.extend(
                    plan.finished
                        .iter()
                        .filter(|f| f.tile == tile)
                        .map(|f| f.round),
                );
            }
            seen
        };
        assert_eq!(
            rounds(true),
            [
                CubeRound::Plain,
                CubeRound::Bounce,
                CubeRound::Summed,
                CubeRound::Later
            ],
            "lit by nothing, by its first round, by one bounce more, then by the sum"
        );
        assert_eq!(
            rounds(false),
            [CubeRound::Plain],
            "something else lights it"
        );
        // A round asked for later is lit by a settled light.
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        for _ in 0..12 {
            c.plan(Vec3::ZERO, Vec3::Y, &[], 6, true);
        }
        c.invalidate();
        let plan = c.plan(Vec3::ZERO, Vec3::Y, &[], 6, true);
        assert_eq!(plan.finished[0].round, CubeRound::Later);
    }

    #[test]
    fn a_room_that_settles_has_the_rooms_beside_it_drawn_once_more() {
        let mut c = CubeSet::new();
        // The camera's room, the room through its wall (0.2 m of wall between them), a room down
        // the street, and the room over the camera's.
        let over = CubeVolume::aligned(
            Vec3::new(0.0, 4.8, 0.0),
            Vec3::new(-3.0, 3.3, -3.0),
            Vec3::new(3.0, 6.3, 3.0),
        );
        c.set_volumes(vec![room(0.0), room(6.2), room(60.0), over]);
        assert!(c.volumes[0].beside(&c.volumes[1]) && c.volumes[1].beside(&c.volumes[0]));
        assert!(!c.volumes[0].beside(&c.volumes[2]), "too far");
        assert!(!c.volumes[0].beside(&c.volumes[3]), "another storey");
        // A turned room beside the camera's, corner to wall.
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let turned = CubeVolume::of_room(
            [
                Vec2::new(3.3, 0.0),
                Vec2::new(3.3 + 2.0 * s, 2.0 * s),
                Vec2::new(3.3 + 4.0 * s, 0.0),
                Vec2::new(3.3 + 2.0 * s, -2.0 * s),
            ],
            0.0,
            3.0,
        );
        assert!(c.volumes[0].beside(&turned) && turned.beside(&c.volumes[0]));
        // Frame by frame, a face each: the camera's room settles first, and nothing asks for more.
        let frames = 6 * (1 + BOUNCE_ROUNDS as usize);
        for _ in 0..frames {
            c.plan(Vec3::ZERO, Vec3::Y, &[], 1, true);
        }
        assert!(c.slots[0].unwrap().settled && !c.slots[0].unwrap().again);
        assert!(!c.slots[1].unwrap().settled);
        // The street's cube where the camera stands comes next, then the room beside, then the
        // room over the camera's: when the room beside settles, the camera's room, which drew it
        // dark, is asked for one more round; the others are not.
        for _ in 0..3 * frames {
            c.plan(Vec3::ZERO, Vec3::Y, &[], 1, true);
        }
        assert!(c.slots[1].unwrap().settled);
        assert!(
            c.slots[0].unwrap().again,
            "the room beside has its light now"
        );
        assert!(!c.slots[3].unwrap().again && !c.slots[1].unwrap().again);
        // Without the cubes' own light (the probes light the faces), none is asked for.
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0), room(6.2)]);
        for _ in 0..4 * frames {
            c.plan(Vec3::ZERO, Vec3::Y, &[], 1, false);
        }
        assert!(c.slots[1].unwrap().whole && !c.slots[0].unwrap().again);
    }

    #[test]
    fn a_rooms_openings_are_the_far_sides_of_its_recesses_and_doorways() {
        // A room 6 m square round the origin, from 0 to 3 m.
        let v = room(0.0);
        // A window's recess in its +x wall, 0.4 m thick, 1.2 m wide, from 0.9 to 2.3 m: the light
        // comes in at its outer face, and the way in is towards the room.
        let recess = [
            Vec2::new(3.0, -0.6),
            Vec2::new(3.4, -0.6),
            Vec2::new(3.4, 0.6),
            Vec2::new(3.0, 0.6),
        ];
        let window = v.portal_of(recess, 0.9, 2.3).unwrap();
        assert!((window.center - Vec3::new(3.4, 1.6, 0.0)).length() < 1e-5);
        assert!((window.inward - Vec2::new(-1.0, 0.0)).length() < 1e-5);
        assert!((window.half - Vec2::new(0.6, 0.7)).length() < 1e-5);
        assert!((window.depth - 0.4).abs() < 1e-5, "its recess's depth");
        // The same outline the other way round gives the same opening.
        let mut back = recess;
        back.reverse();
        assert_eq!(
            v.portal_of(back, 0.9, 2.3).map(|p| p.inward),
            Some(window.inward)
        );
        // A doorway in its -z wall, to the room beyond: its far side.
        let doorway = [
            Vec2::new(-0.5, -3.0),
            Vec2::new(0.5, -3.0),
            Vec2::new(0.5, -3.2),
            Vec2::new(-0.5, -3.2),
        ];
        let door = v.portal_of(doorway, 0.0, 2.1).unwrap();
        assert!((door.center - Vec3::new(0.0, 1.05, -3.2)).length() < 1e-5);
        assert!((door.inward - Vec2::new(0.0, 1.0)).length() < 1e-5);
        assert!((door.depth - 0.2).abs() < 1e-5, "its wall's thickness");
        // An outline with no width is no opening.
        assert!(v.portal_of([Vec2::ZERO; 4], 0.0, 2.0).is_none());
        // The largest are kept, and the table carries them.
        let slit = CubePortal {
            half: Vec2::new(0.1, 0.1),
            ..window
        };
        let lit = v.lit_through(vec![slit, door, slit, window, slit, slit]);
        assert_eq!(lit.portals[0], door);
        assert_eq!(lit.portals[1], window);
        assert_eq!(lit.portals[5], slit);
        assert_eq!(lit.portals[CUBE_PORTALS - 1], CubePortal::default());
        let mut c = CubeSet::new();
        c.set_volumes(vec![lit]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        let set = c.table(0);
        let record = set.patches_of(0);
        // The doorway first: its middle; the way its side along the wall runs and its half
        // width; its upright side's; the way it lights (the room's) and its depth.
        assert_eq!(record[0], [0.0, 1.05, -3.2, CUBE_PATCH_OPENING]);
        assert_eq!(record[1], [-1.0, 0.0, 0.0, 0.5]);
        assert_eq!(record[2], [0.0, 1.0, 0.0, 1.05]);
        assert_eq!(record[3], [0.0, 0.0, 1.0, door.depth]);
        assert_eq!(
            record[4],
            window.center.extend(CUBE_PATCH_OPENING).to_array()
        );
        assert_eq!(record[4 * 6][3], 0.0, "no sun's patch indoors");
        // The four largest alone, as before #466.
        let four = c.table_of(0, CUBE_STANDING);
        assert_eq!(four.patches_of(0)[4 * 3][3], CUBE_PATCH_OPENING);
        assert_eq!(four.patches_of(0)[4 * 4][3], 0.0);
        assert_eq!(set.patches_of(1)[0][3], 0.0, "the next cube's are its own");
    }

    #[test]
    fn the_sun_through_an_outside_opening_leaves_its_patch_on_the_floor() {
        // The room of the test above, its window in the +x wall leading outdoors.
        let v = room(0.0);
        let window = CubePortal {
            center: Vec3::new(3.4, 1.6, 0.0),
            inward: Vec2::new(-1.0, 0.0),
            half: Vec2::new(0.6, 0.7),
            depth: 0.4,
            outside: true,
            shut: false,
        };
        // The sun 45 degrees up in the east, straight through it: the patch lies as far in as the
        // window's middle is high, as long as the window is tall, and looks up.
        let sun = Vec3::new(1.0, 1.0, 0.0).normalize();
        let patch = v.sun_patch(&window, sun).unwrap();
        assert!(
            patch.center.distance(Vec3::new(1.8, 0.0, 0.0)) < 1e-5,
            "{}",
            patch.center
        );
        assert!((patch.u.length() - 0.6).abs() < 1e-5 && patch.u.y == 0.0);
        assert!(
            patch.v.distance(Vec3::new(-0.7, 0.0, 0.0)) < 1e-5,
            "{}",
            patch.v
        );
        assert!(patch.v.cross(patch.u).normalize().distance(Vec3::Y) < 1e-5);
        assert_eq!(patch.kind, CUBE_PATCH_SUN);
        // From the side the patch slants with the sun's rays.
        let side = Vec3::new(1.0, 1.0, 1.0).normalize();
        let slanted = v.sun_patch(&window, side).unwrap();
        assert!(
            slanted.v.distance(Vec3::new(-0.7, 0.0, -0.7)) < 1e-5,
            "{}",
            slanted.v
        );
        assert!(slanted.v.cross(slanted.u).y > 0.0);
        // None from behind the wall, by night, from too low, or through a doorway indoors.
        assert!(
            v.sun_patch(&window, Vec3::new(-1.0, 1.0, 0.0).normalize())
                .is_none()
        );
        assert!(
            v.sun_patch(&window, Vec3::new(1.0, -0.2, 0.0).normalize())
                .is_none()
        );
        assert!(
            v.sun_patch(&window, Vec3::new(1.0, 0.1, 0.0).normalize())
                .is_none()
        );
        let indoors = CubePortal {
            outside: false,
            ..window
        };
        assert!(v.sun_patch(&indoors, sun).is_none());
        // The table carries it after the openings, under the sun the cube was drawn under.
        let mut c = CubeSet::new();
        c.set_volumes(vec![v.lit_through(vec![window])]);
        c.plan(Vec3::ZERO, sun, &[], 6, false);
        let set = c.table(0);
        let record = set.patches_of(0);
        assert_eq!(record[0][3], CUBE_PATCH_OUTDOORS, "it leads outdoors");
        assert_eq!(
            record[4],
            patch.center.extend(CUBE_PATCH_SUN).to_array(),
            "the sun's, inside its first opening"
        );
        assert!(Vec3::from_slice(&record[7][..3]).distance(Vec3::Y) < 1e-5);
        assert_eq!(record[8][3], 0.0);
    }

    #[test]
    fn the_table_lists_the_cubes_past_the_shadings_too() {
        let mut c = CubeSet::new();
        c.set_volumes((0..CUBE_LIST + 5).map(|i| room(i as f32 * 2.0)).collect());
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        let set = c.table(0);
        assert_eq!(
            set.count as usize, CUBE_LIST,
            "what the shading looks through"
        );
        assert_eq!(set.total as usize, CUBE_LIST + 5, "every cube with a tile");
        let last = c.slots[CUBE_LIST + 4].unwrap().tile;
        assert_eq!(set.cubes[CUBE_LIST + 4].tile[..2], last);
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
    fn a_drawn_curtain_shuts_its_opening() {
        // A window in the room's +x wall, its glass a few centimetres on the street's side of it.
        let window = CubePortal {
            center: Vec3::new(3.4, 1.6, 0.0),
            inward: Vec2::new(-1.0, 0.0),
            half: Vec2::new(0.6, 0.7),
            depth: 0.4,
            outside: true,
            shut: false,
        };
        assert!(window.holds(Vec3::new(3.425, 2.2, 0.55)), "a pane's corner");
        assert!(!window.holds(Vec3::new(3.425, 2.2, 0.9)), "past its side");
        assert!(!window.holds(Vec3::new(3.425, 2.6, 0.0)), "over its head");
        assert!(
            !window.holds(Vec3::new(3.7, 1.6, 0.0)),
            "the wall's outer face"
        );
        assert!(!CubePortal::default().holds(Vec3::ZERO), "no opening");
        // Shut, no sun comes in through it, and the table says so to the shading.
        let shut = CubePortal {
            shut: true,
            ..window
        };
        let v = room(0.0);
        let sun = Vec3::new(1.0, 1.0, 0.0).normalize();
        assert!(v.sun_patch(&window, sun).is_some());
        assert!(v.sun_patch(&shut, sun).is_none());
        let mut c = CubeSet::new();
        c.set_volumes(vec![v.lit_through(vec![shut])]);
        c.plan(Vec3::ZERO, sun, &[], 6, false);
        let set = c.table(0);
        assert_eq!(set.patches_of(0)[0][3], CUBE_PATCH_SHUT);
        // And its outline, which is where the room's cube stops.
        assert_eq!(
            set.outlines_of(0)[0],
            window.center.extend(CUBE_OUTLINE_SHUT).to_array()
        );
        assert_eq!(set.outlines_of(0)[1], [-1.0, 0.0, 0.6, 0.7]);
        assert_eq!(set.outlines_of(0)[2], [0.0; 4], "none after it");
    }

    #[test]
    fn a_room_knows_its_outer_walls_from_its_house_body() {
        // The room of these tests, 6 m by 6 m round the origin, in a house whose body reaches
        // 0.3 m past it on three sides and 5 m past its +x side, where the next room is.
        let body = |p: Vec3| {
            (-3.3..=8.0).contains(&p.x) && (-3.3..=3.3).contains(&p.z) && (0.0..=3.0).contains(&p.y)
        };
        let v = room(0.0).with_outer_walls(body);
        assert_eq!(v.outer, [true, false, true, true], "-x, +x, -z, +z");
        // A room in no body says none: the other side of its walls could be a landing.
        assert_eq!(room(20.0).with_outer_walls(body).outer, [false; 4]);
        // A side most of which another wing covers is no outer wall; half of it is not most.
        let wing = |p: Vec3| body(p) || ((-3.3..=1.0).contains(&p.x) && (3.3..=9.0).contains(&p.z));
        assert_eq!(
            room(0.0).with_outer_walls(wing).outer,
            [true, false, true, false]
        );
        // The turned room's sides are its own frame's.
        let turned = turned_room();
        let middle = turned.scene((turned.min + turned.max) * 0.5);
        let round = |p: Vec3| p.distance(Vec3::new(middle.x, p.y, middle.z)) < 2.2;
        assert_eq!(
            turned.with_outer_walls(round).outer,
            [true, true, false, false],
            "2.6 m to the points past its ends, 1.9 m at most to those past its sides"
        );
        // The table carries them beside the cube's being whole.
        let mut c = CubeSet::new();
        c.set_volumes(vec![v]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        let bits = c.table(0).cubes[0].tile[2];
        assert_eq!(bits >> CUBE_OUTER_SHIFT, 0b1101);
        assert_eq!(bits & !CUBE_WHOLE, 0b1101 << CUBE_OUTER_SHIFT);
    }

    #[test]
    fn a_room_says_the_outline_of_every_opening_it_has() {
        // Ten windows in a row, each narrower than the one before: more than a cube keeps to
        // light its room, fewer than it says the outlines of.
        let window = |k: usize| CubePortal {
            center: Vec3::new(3.4, 1.6, k as f32),
            inward: Vec2::new(-1.0, 0.0),
            half: Vec2::new(0.6 - 0.01 * k as f32, 0.7),
            depth: 0.4,
            outside: true,
            shut: false,
        };
        let ten = room(0.0).lit_through((0..10).map(window).collect());
        assert_eq!(ten.portals[CUBE_PORTALS - 1], window(7));
        assert_eq!(ten.outlines[9], window(9));
        assert_eq!(ten.outlines[10], CubePortal::default());
        assert!(!ten.more_openings);
        // A cube given no openings says none: its reach is all round, as before.
        assert_eq!(room(0.0).outlines, [CubePortal::default(); CUBE_OUTLINES]);
        let mut c = CubeSet::new();
        c.set_volumes(vec![ten, room(10.0)]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 12, false);
        let set = c.table(0);
        assert_eq!(set.count, 2);
        assert_eq!(
            set.outlines_of(0)[2 * 9],
            window(9).center.extend(CUBE_OUTLINE_OPEN).to_array()
        );
        assert_eq!(
            set.outlines_of(0)[2 * 9 + 1],
            [-1.0, 0.0, window(9).half.x, 0.7]
        );
        assert_eq!(set.outlines_of(0)[2 * 10], [0.0; 4]);
        assert_eq!(set.outlines_of(1)[0], [0.0; 4], "the room with none");
        // Seventeen: the table holds sixteen and says there are more.
        let many = room(0.0).lit_through((0..17).map(window).collect());
        assert!(many.more_openings);
        let mut c = CubeSet::new();
        c.set_volumes(vec![many]);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, false);
        let set = c.table(0);
        assert_eq!(
            set.outlines_of(0)[0][3],
            CUBE_OUTLINE_OPEN + CUBE_OUTLINE_MORE
        );
        assert_eq!(set.outlines_of(0)[2 * 15][3], CUBE_OUTLINE_OPEN);
    }

    #[test]
    fn from_inside_a_room_the_street_cube_stands_outside_its_opening() {
        let door = CubePortal {
            center: Vec3::new(3.0, 1.0, 0.0),
            inward: Vec2::new(-1.0, 0.0),
            half: Vec2::new(0.5, 1.0),
            depth: 0.2,
            outside: true,
            shut: false,
        };
        // A room with no way out: its own cube stands for it, in the room and on its floor.
        let mut c = CubeSet::new();
        c.set_volumes(vec![room(0.0)]);
        c.plan(Vec3::new(1.0, 1.5, -2.0), Vec3::Y, &[], 6, true);
        c.plan(Vec3::ZERO, Vec3::Y, &[], 6, true);
        assert_eq!(c.len(), 1, "the room alone");
        // A doorway to the next room is no way out either.
        let inner = CubePortal {
            outside: false,
            ..door
        };
        c.set_volumes(vec![room(0.0).lit_through(vec![inner])]);
        c.plan(Vec3::new(1.0, 1.5, -2.0), Vec3::Y, &[], 6, true);
        assert_eq!(c.len(), 1);
        // With a door to the garden: the street's cube 1.5 m outside it, at the door's height.
        c.set_volumes(vec![room(0.0).lit_through(vec![inner, door])]);
        c.plan(Vec3::new(1.0, 1.5, -2.0), Vec3::Y, &[], 6, true);
        assert_eq!(c.len(), 2);
        assert!(c.street[1]);
        assert_eq!(c.volumes[1].center, Vec3::new(4.5, 1.0, 0.0));
        // Out of the door and back in: the cube made outside is near enough, and stays.
        c.plan(Vec3::new(6.0, 1.5, 0.0), Vec3::Y, &[], 6, true);
        c.plan(Vec3::new(1.0, 1.5, 0.0), Vec3::Y, &[], 6, true);
        assert_eq!(c.len(), 2);
        // A door that gives on another room's volume is no place for it.
        c.set_volumes(vec![room(0.0).lit_through(vec![door]), room(6.0)]);
        c.plan(Vec3::new(1.0, 1.5, -2.0), Vec3::Y, &[], 6, true);
        assert_eq!(c.len(), 2, "the two rooms");
    }

    /// The cubes a point's grid cell names, as the shading reads them (`cube_cell` in
    /// `reflection_cubes.slang`): `None` for the whole list.
    fn cell_names(set: &GpuCubeSet, x: f32, z: f32) -> Option<Vec<u32>> {
        if set.grid[3] == 0.0 {
            return None;
        }
        let at = (Vec2::new(x, z) - Vec2::new(set.grid[0], set.grid[1])) * set.grid[2];
        if at.min_element() < 0.0 || at.max_element() >= CUBE_GRID as f32 {
            return Some(Vec::new());
        }
        let k = at.y as usize * CUBE_GRID + at.x as usize;
        let bytes = (0..CUBE_CELL_MOST)
            .map(|j| {
                let w = 2 * k + j / 4;
                (set.cells[w / 4][w % 4] >> (8 * (j % 4))) & 0xFF
            })
            .collect::<Vec<_>>();
        if bytes[0] == 0xFE {
            return None;
        }
        Some(bytes.into_iter().take_while(|&b| b != 0xFF).collect())
    }

    #[test]
    fn a_point_looks_through_the_cubes_whose_reach_its_grid_cell_meets() {
        // Three rooms in a row, 10 m apart, and a turned one; all listed.
        let mut volumes = vec![room(0.0), room(10.0), room(20.0), turned_room()];
        let mut set = GpuCubeSet::zeroed();
        set.cells = [[u32::MAX; 4]; CUBE_GRID * CUBE_GRID / 2];
        lay_grid(&mut set, &volumes.iter().collect::<Vec<_>>());
        // In the middle room, it and no other; its walls' outer metre too.
        assert_eq!(cell_names(&set, 10.0, 0.0), Some(vec![1]));
        assert_eq!(cell_names(&set, 13.8, 0.0), Some(vec![1]));
        // Between two rooms' reaches, nothing.
        assert_eq!(cell_names(&set, 15.0, 0.0), Some(vec![]));
        // The turned room: round (10, 20), 4 m by 2 m along (1, 1).
        assert!(cell_names(&set, 10.0, 20.0).unwrap().contains(&3));
        // Past every footprint, nothing.
        assert_eq!(cell_names(&set, -50.0, 0.0), Some(vec![]));
        // Nine rooms over one point: the whole list there.
        volumes = (0..9).map(|_| room(0.0)).collect();
        set.cells = [[u32::MAX; 4]; CUBE_GRID * CUBE_GRID / 2];
        lay_grid(&mut set, &volumes.iter().collect::<Vec<_>>());
        assert_eq!(cell_names(&set, 0.0, 0.0), None);
        // The record the shading reads, as `CubeSet` in `reflection_cubes.slang`.
        assert_eq!(
            std::mem::size_of::<GpuCubeSet>(),
            16 + 64 * 64 + 4096 * 16 + 32 + 8192 * 4 + 1024 * 16
        );
    }

    #[test]
    fn the_list_tells_a_room_from_outside_as_near_as_every_room_is_listed() {
        // Forty rooms in a row, 10 m apart: the 32 nearest the camera listed, the next not.
        let mut c = CubeSet::new();
        c.set_volumes((0..40).map(|k| room(10.0 * k as f32)).collect());
        for _ in 0..40 {
            c.plan(Vec3::new(0.0, 1.5, 0.0), Vec3::Y, &[], 6 * 64, true);
        }
        let set = c.table(0);
        assert_eq!(set.count, CUBE_LIST as u32);
        // The 33rd room's box starts 317 m off (its centre 320, 3 m half a side).
        assert!((set.reach[3] - 317.0).abs() < 1e-3, "{:?}", set.reach);
        // With every room listed, nothing bounds it.
        let mut few = CubeSet::new();
        few.set_volumes(vec![room(0.0), room(10.0)]);
        few.plan(Vec3::new(0.0, 1.5, 0.0), Vec3::Y, &[], 12, true);
        assert_eq!(few.table(0).reach[3], f32::MAX);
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
