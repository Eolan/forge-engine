//! A generic example city for the engine's tests, tools and docs: a square frame with a sea to
//! the south-east, a meandering river into it, an old town on the river, perimeter blocks
//! round it, a waterfront, an eco-quarter, a river park and two tram lines. Invented; no real
//! place.

use forge_core::{Seed, dmath};
use glam::DVec2;

use super::{
    BoundaryInfluence, CityParams, DistrictKind, DistrictSpec, LandmarkKind, LandmarkSpec, Pattern,
    SEA, Site, TramLineSpec, Waterway,
};

/// The example's site: `size` metres square, its masks in cells of `cell` metres.
pub fn site(size: f64, cell: f64) -> Site {
    let mut site = Site::flat(size, cell);
    let n = site.water.size;
    // The coast: a gentle curve across the south-east corner.
    for y in 0..n {
        for x in 0..n {
            if is_sea(size, DVec2::new(x as f64 * cell, y as f64 * cell)) {
                site.water.set(x, y, SEA);
            }
        }
    }
    // The river from the west edge to the sea, meandering.
    let centreline: Vec<DVec2> = (0..=60).map(|i| river_at(size, i as f64 / 60.0)).collect();
    site.rivers.push(Waterway {
        name: "river".into(),
        centreline,
        width: RIVER_WIDTH,
    });
    site.paint_rivers();
    site
}

/// Whether `p` (metres from the north-west corner of a site of `size`, past its frame too) lies on
/// the sea's side of the example's coast: a gentle curve across the south-east corner, which goes
/// on past the frame for the surroundings (D-113).
pub fn is_sea(size: f64, p: DVec2) -> bool {
    let u = p / size;
    let coast = 1.55 - 0.08 * dmath::sin(u.y * 7.0);
    u.x + u.y > coast
}

/// How far `p` lies past the example's coast towards the sea, metres, negative on the land's side:
/// the curve's function over its gradient's length (D-113). Positive exactly where [`is_sea`].
pub fn coast_side(size: f64, p: DVec2) -> f64 {
    let u = p / size;
    let f = u.x + u.y - (1.55 - 0.08 * dmath::sin(u.y * 7.0));
    let slope = DVec2::new(1.0, 1.0 + 0.56 * dmath::cos(u.y * 7.0)).length();
    f * size / slope
}

/// The example river's width, metres.
pub const RIVER_WIDTH: f64 = 90.0;

/// The example river's centreline at `t`: 0 at the west edge of a site of `size`, 1 where it
/// reaches the sea, below 0 its course upstream past the frame (D-113).
pub fn river_at(size: f64, t: f64) -> DVec2 {
    let x = t * size * 0.86;
    let y = size * (0.42 + 0.30 * t + 0.05 * dmath::sin(t * 9.0));
    DVec2::new(x, y)
}

/// The example's parameters for a site of `size` metres.
pub fn params(size: f64) -> CityParams {
    let at = |x: f64, y: f64| DVec2::new(x * size, y * size);
    let district = |name: &str,
                    kind: DistrictKind,
                    anchor: DVec2,
                    radius: f64,
                    pattern: Pattern,
                    angle: f64,
                    spacing: f64,
                    lot: f64,
                    floors: (u8, u8)| DistrictSpec {
        name: name.into(),
        kind,
        anchor,
        radius,
        pattern,
        grid_angle: angle,
        street_spacing: spacing,
        lot_area: lot,
        floors,
        depth: None,
        tiled_roofs: None,
        gaps: None,
        run: None,
    };
    let r = size;
    CityParams {
        seed: Seed::new(20_261_011),
        districts: vec![
            district(
                "old town",
                DistrictKind::OldTown,
                at(0.42, 0.50),
                0.13 * r,
                Pattern::Organic(1.4),
                0.35,
                70.0,
                220.0,
                (3, 5),
            ),
            district(
                "ring north",
                DistrictKind::Perimeter,
                at(0.40, 0.30),
                0.22 * r,
                Pattern::Grid,
                0.12,
                115.0,
                450.0,
                (6, 8),
            ),
            district(
                "ring south",
                DistrictKind::Perimeter,
                at(0.48, 0.75),
                0.22 * r,
                Pattern::Grid,
                0.62,
                115.0,
                450.0,
                (6, 8),
            ),
            district(
                "waterfront",
                DistrictKind::Waterfront,
                at(0.78, 0.62),
                0.16 * r,
                Pattern::Grid,
                -0.75,
                130.0,
                700.0,
                (5, 9),
            ),
            district(
                "eco-quarter",
                DistrictKind::Eco,
                at(0.14, 0.24),
                0.18 * r,
                Pattern::Grid,
                0.0,
                160.0,
                900.0,
                (5, 8),
            ),
            district(
                "river park",
                DistrictKind::Park,
                at(0.12, 0.50),
                0.12 * r,
                Pattern::Grid,
                0.3,
                200.0,
                1000.0,
                (0, 0),
            ),
            district(
                "courtyards",
                DistrictKind::Courtyard,
                at(0.20, 0.80),
                0.20 * r,
                Pattern::Grid,
                0.5,
                125.0,
                500.0,
                (5, 7),
            ),
        ],
        main_spacing: 0.11 * r,
        boundary: BoundaryInfluence {
            strength: 2.0,
            reach: 0.03 * r,
        },
        max_bridge: 260.0,
        centre: at(0.44, 0.52),
        tram_lines: vec![
            TramLineSpec {
                name: "T1".into(),
                colour: [220, 40, 60],
                waypoints: vec![at(0.10, 0.20), at(0.44, 0.52), at(0.80, 0.60)],
            },
            TramLineSpec {
                name: "T2".into(),
                colour: [30, 110, 200],
                waypoints: vec![at(0.45, 0.08), at(0.44, 0.52), at(0.30, 0.90)],
            },
        ],
        stop_spacing: 450.0,
        stop_target: 0.0,
        max_extra_lines: 0,
        boat_gap: 700.0,
        landmarks: vec![
            LandmarkSpec {
                name: "market hall".into(),
                anchor: at(0.42, 0.48),
                kind: LandmarkKind::MarketHall,
            },
            LandmarkSpec {
                name: "harbour house".into(),
                anchor: at(0.84, 0.70),
                kind: LandmarkKind::TerracedHall,
            },
            // On the river upstream of the old town's bridge (the river's t = 0.43).
            LandmarkSpec {
                name: "weir bridge".into(),
                anchor: at(0.37, 0.516),
                kind: LandmarkKind::WeirBridge,
            },
        ],
        park_reach: 300.0,
        park_min_area: 10_000.0,
        park_share_cap: 0.22,
        forest_above: f32::MAX,
        forest_slope: f32::MAX,
        reach: None,
        max_block: None,
        forest: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The coast's distance is positive exactly where the coast's test says sea, in the frame and
    /// past it (D-113's surroundings), and about a metre a metre across the coast.
    #[test]
    fn the_coast_side_agrees_with_the_coast() {
        let size = 600.0;
        for y in -40..80 {
            for x in -40..80 {
                let p = DVec2::new(f64::from(x) * 97.0, f64::from(y) * 97.0);
                assert_eq!(coast_side(size, p) > 0.0, is_sea(size, p), "at {p}");
            }
        }
        // Along the diagonal the coast crosses at x + y = 1.55 − 0.08 sin(7 y) (in the frame's
        // sides): a step of 10 m across it moves the distance by about 10 m.
        let a = DVec2::new(400.0, 400.0);
        let n = DVec2::new(1.0, 1.0).normalize();
        let step = coast_side(size, a + n * 10.0) - coast_side(size, a);
        assert!((step - 10.0).abs() < 4.0, "step {step}");
    }

    /// The river's centreline at 0 and 1 is the site's, and goes on upstream past the west edge.
    #[test]
    fn the_river_goes_on_upstream() {
        let size = 600.0;
        let site = site(size, 10.0);
        let line = &site.rivers[0].centreline;
        assert_eq!(river_at(size, 0.0), line[0]);
        assert_eq!(river_at(size, 1.0), line[line.len() - 1]);
        assert!(river_at(size, -5.0).x < -2000.0);
    }
}
