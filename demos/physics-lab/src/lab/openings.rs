//! `physics-lab --lab openings` (#446): three rooms of matte white walls in a row, the first
//! lit through one open window, the second only through the doorway from the first, the third
//! only through a doorway from the second, with the village's regions (D-068) and room grids
//! (D-078). It measures what an opening lets into a house's probes against the path
//! (`r.gi.reference 4`), one room further from it at each step: on the village's landing, lit
//! from its hall's openings, the probes read twice the path's light.
//!
//! The rooms are 4 m square and 2.7 m high inside, on a floor slab 0.15 m over the lab's ground,
//! under a ceiling slab; walls 0.3 m thick as the village's. The window, 1.2 m wide and 1.4 m
//! high from a sill 0.9 m up, opens room A's south wall (+z) with no glass: the probes and the
//! path pass clear glass alike, two panes at most, so an open hole tells the same. The doorways,
//! 0.9 m wide and 2.1 m high, open the walls between A (west) and B, mid-wall, and between B and
//! C (east), by the north wall, so that C sees none of A. Nothing moves.

use glam::{Mat4, Vec2, Vec3};

use forge_geom::city::{Block, PropKind, PropSpec};
use forge_render::{RegionKind, RegionVolume};

/// The floor's top inside, over the lab's ground at 0, metres.
pub(super) const FLOOR: f32 = 0.15;
/// The rooms' height inside.
const HEIGHT: f32 = 2.7;
/// The walls' and the ceiling's thickness.
const WALL: f32 = 0.3;
/// Room A inside: x from 0 to `SIDE`, z from `-SIDE` to 0; room B east of it past the wall
/// between them.
const SIDE: f32 = 4.0;
/// Room B's west face.
const B_WEST: f32 = SIDE + WALL;
/// Room B's east face.
const B_EAST: f32 = B_WEST + SIDE;
/// Room C's west and east faces.
const C_WEST: f32 = B_EAST + WALL;
const C_EAST: f32 = C_WEST + SIDE;
/// The window: its span along x, its sill and head over the floor.
const WINDOW_X: (f32, f32) = (1.4, 2.6);
const SILL: f32 = 0.9;
const HEAD: f32 = 2.3;
/// The doorways: their spans along z (A to B mid-wall, B to C by the north wall), their head
/// over the floor.
const DOOR_Z: (f32, f32) = (-2.45, -1.55);
const DOOR2_Z: (f32, f32) = (-3.6, -2.7);
const DOOR_HEAD: f32 = 2.1;

/// The props' halves, in this order: the floor slab, the ceiling slab, the south wall's west and
/// east parts and its pieces under and over the window, the north wall, a side wall (west and
/// east), a part of the wall between A and B (either side of its doorway), a doorway's lintel,
/// and the parts of the wall between B and C north and south of its doorway.
const HALVES: [[f32; 3]; 12] = {
    let x0 = -WALL;
    let x1 = C_EAST + WALL;
    let wall_half = 0.5 * HEIGHT;
    [
        [0.5 * (x1 - x0), 0.5 * FLOOR, 0.5 * (SIDE + 2.0 * WALL)],
        [0.5 * (x1 - x0), 0.5 * WALL, 0.5 * (SIDE + 2.0 * WALL)],
        [0.5 * (WINDOW_X.0 - x0), wall_half, 0.5 * WALL],
        [0.5 * (x1 - WINDOW_X.1), wall_half, 0.5 * WALL],
        [0.5 * (WINDOW_X.1 - WINDOW_X.0), 0.5 * SILL, 0.5 * WALL],
        [
            0.5 * (WINDOW_X.1 - WINDOW_X.0),
            0.5 * (HEIGHT - HEAD),
            0.5 * WALL,
        ],
        [0.5 * (x1 - x0), wall_half, 0.5 * WALL],
        [0.5 * WALL, wall_half, 0.5 * SIDE],
        [0.5 * WALL, wall_half, 0.5 * (SIDE + DOOR_Z.0)],
        [
            0.5 * WALL,
            0.5 * (HEIGHT - DOOR_HEAD),
            0.5 * (DOOR_Z.1 - DOOR_Z.0),
        ],
        [0.5 * WALL, wall_half, 0.5 * (SIDE + DOOR2_Z.0)],
        [0.5 * WALL, wall_half, -0.5 * DOOR2_Z.1],
    ]
};

/// The props' names (`city-blocks`' material table: the floor concrete, the rest white matte).
const NAMES: [&str; 12] = [
    "lab-openings-floor",
    "lab-openings-ceiling",
    "lab-openings-south-west",
    "lab-openings-south-east",
    "lab-openings-sill",
    "lab-openings-head",
    "lab-openings-north",
    "lab-openings-side",
    "lab-openings-between",
    "lab-openings-lintel",
    "lab-openings-north-part",
    "lab-openings-south-part",
];

/// How many props the scene adds.
pub(super) const PROPS: usize = NAMES.len();

/// The props, in [`NAMES`]' order.
pub(super) fn props() -> Vec<PropSpec> {
    NAMES
        .iter()
        .zip(HALVES)
        .map(|(name, half)| PropSpec {
            name: (*name).to_owned(),
            kind: PropKind::Block(Block {
                half,
                radius: 0.002,
                segments: 4,
            }),
        })
        .collect()
}

/// Where the props stand (`first`: the floor's prop, the others after it as in [`props`]).
pub(super) fn build(first: usize) -> Vec<(usize, Mat4)> {
    let at = |prop: usize, x: f32, y: f32, z: f32| {
        (first + prop, Mat4::from_translation(Vec3::new(x, y, z)))
    };
    let x0 = -WALL;
    let x1 = C_EAST + WALL;
    let mid_x = 0.5 * (x0 + x1);
    let mid_z = -0.5 * SIDE;
    let wall_y = FLOOR + 0.5 * HEIGHT;
    let south_z = 0.5 * WALL;
    let window_x = 0.5 * (WINDOW_X.0 + WINDOW_X.1);
    let mut statics = vec![
        at(0, mid_x, 0.5 * FLOOR, mid_z),
        at(1, mid_x, FLOOR + HEIGHT + 0.5 * WALL, mid_z),
        at(2, 0.5 * (x0 + WINDOW_X.0), wall_y, south_z),
        at(3, 0.5 * (WINDOW_X.1 + x1), wall_y, south_z),
        at(4, window_x, FLOOR + 0.5 * SILL, south_z),
        at(5, window_x, FLOOR + 0.5 * (HEAD + HEIGHT), south_z),
        at(6, mid_x, wall_y, -SIDE - 0.5 * WALL),
        at(7, -0.5 * WALL, wall_y, mid_z),
        at(7, C_EAST + 0.5 * WALL, wall_y, mid_z),
    ];
    let between_x = SIDE + 0.5 * WALL;
    statics.push(at(8, between_x, wall_y, 0.5 * (-SIDE + DOOR_Z.0)));
    statics.push(at(8, between_x, wall_y, 0.5 * DOOR_Z.1));
    statics.push(at(
        9,
        between_x,
        FLOOR + 0.5 * (DOOR_HEAD + HEIGHT),
        0.5 * (DOOR_Z.0 + DOOR_Z.1),
    ));
    let between2_x = B_EAST + 0.5 * WALL;
    statics.push(at(10, between2_x, wall_y, 0.5 * (-SIDE + DOOR2_Z.0)));
    statics.push(at(11, between2_x, wall_y, 0.5 * DOOR2_Z.1));
    statics.push(at(
        9,
        between2_x,
        FLOOR + 0.5 * (DOOR_HEAD + HEIGHT),
        0.5 * (DOOR2_Z.0 + DOOR2_Z.1),
    ));
    statics
}

/// The rooms' regions as the village lays out a house's (`probe_regions` in `city-plan`): the
/// body round them, rooms A (1), B (2) and C (3), the doorways between them, and the window's
/// inner and outer reveals split where the village's glass would stand.
pub(super) fn regions() -> Vec<RegionVolume> {
    let quad = |x0: f32, z0: f32, x1: f32, z1: f32| {
        [
            Vec2::new(x0, z0),
            Vec2::new(x1, z0),
            Vec2::new(x1, z1),
            Vec2::new(x0, z1),
        ]
    };
    let ceiling = FLOOR + HEIGHT;
    // The village's glass stands two thirds into the wall, 5 cm before its back; the inner reveal
    // starts 5 mm behind it (`probe_regions`' window).
    let from = (WALL * 0.65).clamp(0.12, 0.40) - 0.045;
    let glass_z = WALL - from;
    vec![
        RegionVolume {
            corners: quad(-WALL, -SIDE - WALL, C_EAST + WALL, WALL),
            floor: -0.5,
            ceiling: ceiling + 0.05,
            region: 0,
            other: 0,
            kind: RegionKind::Solid,
        },
        RegionVolume {
            corners: quad(0.0, -SIDE, SIDE, 0.0),
            floor: FLOOR - 0.15,
            ceiling,
            region: 1,
            other: 1,
            kind: RegionKind::Room,
        },
        RegionVolume {
            corners: quad(B_WEST, -SIDE, B_EAST, 0.0),
            floor: FLOOR - 0.15,
            ceiling,
            region: 2,
            other: 2,
            kind: RegionKind::Room,
        },
        RegionVolume {
            corners: quad(C_WEST, -SIDE, C_EAST, 0.0),
            floor: FLOOR - 0.15,
            ceiling,
            region: 3,
            other: 3,
            kind: RegionKind::Room,
        },
        RegionVolume {
            corners: [
                Vec2::new(B_EAST - 0.01, DOOR2_Z.0),
                Vec2::new(B_EAST - 0.01, DOOR2_Z.1),
                Vec2::new(C_WEST + 0.01, DOOR2_Z.1),
                Vec2::new(C_WEST + 0.01, DOOR2_Z.0),
            ],
            floor: FLOOR - 0.1,
            ceiling: FLOOR + DOOR_HEAD + 0.05,
            region: 2,
            other: 3,
            kind: RegionKind::Doorway,
        },
        // A's side first (its first two corners), B's last.
        RegionVolume {
            corners: [
                Vec2::new(SIDE - 0.01, DOOR_Z.0),
                Vec2::new(SIDE - 0.01, DOOR_Z.1),
                Vec2::new(B_WEST + 0.01, DOOR_Z.1),
                Vec2::new(B_WEST + 0.01, DOOR_Z.0),
            ],
            floor: FLOOR - 0.1,
            ceiling: FLOOR + DOOR_HEAD + 0.05,
            region: 1,
            other: 2,
            kind: RegionKind::Doorway,
        },
        RegionVolume {
            corners: quad(WINDOW_X.0, -0.01, WINDOW_X.1, glass_z),
            floor: FLOOR + SILL - 0.05,
            ceiling: FLOOR + HEAD + 0.05,
            region: 1,
            other: 1,
            kind: RegionKind::Recess,
        },
        RegionVolume {
            corners: quad(WINDOW_X.0, glass_z, WINDOW_X.1, WALL + 0.01),
            floor: FLOOR + SILL - 0.05,
            ceiling: FLOOR + HEAD + 0.05,
            region: 0,
            other: 0,
            kind: RegionKind::Recess,
        },
    ]
}

/// The camera's start: in room B's south-east corner at eye height, looking west across it at
/// the doorway.
pub(super) fn camera() -> (Vec3, f32, f32) {
    (Vec3::new(B_EAST - 0.6, FLOOR + 1.5, -0.6), 1.25, -0.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_walls_leave_the_window_and_the_doorway_open() {
        let statics = build(0);
        // Each prop's box in the world.
        let boxes: Vec<(Vec3, Vec3)> = statics
            .iter()
            .map(|(p, m)| {
                let c = m.w_axis.truncate();
                let h = Vec3::from(HALVES[*p]);
                (c - h, c + h)
            })
            .collect();
        let solid = |p: Vec3| {
            boxes
                .iter()
                .any(|(lo, hi)| p.cmpgt(*lo).all() && p.cmplt(*hi).all())
        };
        // The window's middle and the doorway's are open; the walls beside them are not.
        let window = Vec3::new(2.0, FLOOR + 1.6, 0.5 * WALL);
        let door = Vec3::new(SIDE + 0.5 * WALL, FLOOR + 1.0, -2.0);
        assert!(!solid(window) && !solid(door));
        assert!(solid(Vec3::new(1.0, FLOOR + 1.6, 0.5 * WALL)));
        assert!(solid(Vec3::new(SIDE + 0.5 * WALL, FLOOR + 1.0, -3.0)));
        // The rooms are empty inside, closed under the ceiling and over the floor.
        assert!(
            !solid(Vec3::new(2.0, FLOOR + 1.0, -2.0)) && !solid(Vec3::new(6.3, FLOOR + 1.0, -2.0))
        );
        assert!(solid(Vec3::new(2.0, FLOOR + HEIGHT + 0.1, -2.0)));
        assert!(solid(Vec3::new(6.3, 0.5 * FLOOR, -2.0)));
        // Room B's walls are whole but for the doorways; C's but for its own.
        assert!(solid(Vec3::new(B_EAST + 0.5 * WALL, FLOOR + 1.0, -2.0)));
        assert!(!solid(Vec3::new(B_EAST + 0.5 * WALL, FLOOR + 1.0, -3.1)));
        assert!(solid(Vec3::new(6.3, FLOOR + 1.0, 0.5 * WALL)));
        assert!(solid(Vec3::new(C_EAST + 0.5 * WALL, FLOOR + 1.0, -2.0)));
        assert!(!solid(Vec3::new(10.6, FLOOR + 1.0, -2.0)));
    }

    #[test]
    fn the_regions_find_the_rooms_and_the_reveals() {
        let volumes = regions();
        let at = |p: Vec3| forge_render::region_at(&volumes, p);
        assert_eq!(at(Vec3::new(2.0, FLOOR + 1.0, -2.0)).region, 1);
        assert_eq!(at(Vec3::new(6.3, FLOOR + 1.0, -2.0)).region, 2);
        assert_eq!(at(Vec3::new(10.6, FLOOR + 1.0, -2.0)).region, 3);
        assert_eq!(
            at(Vec3::new(B_EAST + 0.15, FLOOR + 1.0, -3.1)).kind,
            RegionKind::Doorway
        );
        let reveal_in = at(Vec3::new(2.0, FLOOR + 1.6, 0.02));
        assert_eq!((reveal_in.kind, reveal_in.region), (RegionKind::Recess, 1));
        let reveal_out = at(Vec3::new(2.0, FLOOR + 1.6, WALL - 0.02));
        assert_eq!(
            (reveal_out.kind, reveal_out.region),
            (RegionKind::Recess, 0)
        );
        assert_eq!(
            at(Vec3::new(SIDE + 0.15, FLOOR + 1.0, -2.0)).kind,
            RegionKind::Doorway
        );
        assert_eq!(
            at(Vec3::new(1.0, FLOOR + 1.6, 0.15)).kind,
            RegionKind::Solid
        );
    }
}
