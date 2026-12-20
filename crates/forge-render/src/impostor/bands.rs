//! D-120's step 1 (#449): the share of an impostor's square that its pixels need, measured on a
//! kind's baked coverage, the drawing unchanged.
//!
//! An impostor is drawn as one square the size of its tree's sphere. A pixel of it is kept where
//! the coverage blended from the three frames round the view is over the frame's noise, so it can
//! be kept wherever one of those frames reads any coverage at the level the tree's size on screen
//! picks. [`band_shares`] works that set out three ways and says what share of the square it is
//! and what share each tighter shape round it would draw: its box, 8 or 4 rows fitted to it
//! (option A), its convex hull (the least any convex polygon draws, option B).
//! - **A frame alone** ([`BandShares::own`]): its own picture, seen along its own direction. No
//!   view but that one reads it alone: the floor under the other two.
//! - **A triangle of the layout** ([`BandShares::triangle`]): the three frames a view blends,
//!   seen from the middle of their triangle. What a table of shapes per triangle would hold.
//! - **A frame and all those beside it** ([`BandShares::around`]): the frame nearest the view
//!   with its eight neighbours (either split of a square of four), seen along its own
//!   direction. What a table of shapes per frame must hold.
//!
//! A frame's picture read from another direction is read where the draw reads it: the point of
//! the view's plane taken onto that frame's own axes (`views_of` in
//! `shaders/impostor_draw.slang`). The directions of two frames side by side are 11° to 30°
//! apart, so a picture read from its neighbour's view is stretched by up to a sixth.

use glam::{IVec2, UVec2, Vec2, Vec3};

use super::{
    ATLAS_TEXELS, BakedAtlases, FRAME_TEXELS, FRAMES, direction, frame_axes, frame_direction,
};

/// The atlas levels measured: a tree of 64 px across reads level 0, one of 8 px level 3.
pub const LEVELS: usize = 4;
/// Texels a shape stands off the set it holds, each way: for the view between two frames, whose
/// plane is not quite the one measured (D-120's "one more texel").
const MARGIN: i32 = 1;
/// A side of a frame, texels.
const SIDE: i32 = FRAME_TEXELS as i32;

/// What each shape would draw of a kind's square at one atlas level, as shares of the square
/// (0 to 1), the mean over the views measured.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LevelShares {
    /// The texels a pixel can be kept at: the least any shape must draw.
    pub kept: f32,
    /// Their box.
    pub tight_box: f32,
    /// 8 rows between their top and foot, each from its leftmost to its rightmost.
    pub rows8: f32,
    /// 4 such rows.
    pub rows4: f32,
    /// Their convex hull.
    pub hull: f32,
    /// The view whose 8 rows draw the most.
    pub rows8_worst: f32,
}

/// A kind's shares ([`band_shares`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BandShares {
    /// The share of a frame's own texels the mesh covers at all, the mean over the frames.
    pub covered: f32,
    /// Each level's shapes round a frame's own picture, the mean over the frames.
    pub own: [LevelShares; LEVELS],
    /// Each level's shapes round the three frames of a triangle of the layout, seen from its
    /// middle: the mean over the triangles.
    pub triangle: [LevelShares; LEVELS],
    /// Each level's shapes round a frame and the eight beside it, seen along its direction: the
    /// mean over the frames.
    pub around: [LevelShares; LEVELS],
}

/// A frame's texels as a set, row by row.
type Mask = Vec<bool>;

fn at(mask: &Mask, x: i32, y: i32) -> bool {
    (0..SIDE).contains(&x) && (0..SIDE).contains(&y) && mask[(y * SIDE + x) as usize]
}

/// `mask` with every texel within `by` texels of one of its own, each way.
fn dilated(mask: &Mask, by: i32) -> Mask {
    // Along x, then along y: a square's reach.
    let pass = |source: &Mask, along_x: bool| -> Mask {
        (0..SIDE * SIDE)
            .map(|i| {
                let (x, y) = (i % SIDE, i / SIDE);
                (-by..=by).any(|d| {
                    if along_x {
                        at(source, x + d, y)
                    } else {
                        at(source, x, y + d)
                    }
                })
            })
            .collect()
    };
    pass(&pass(mask, true), false)
}

/// The texels of a frame where a filtered read at `level` can find coverage: the level's texels
/// that hold any (a level's texel is the mean of its 2^level × 2^level), and half such a texel
/// round them, which a bilinear read reaches (a whole texel at level 0, to stay on the grid).
fn reach(covered: &Mask, level: usize) -> Mask {
    let size = 1 << level;
    let coarse: Mask = (0..SIDE * SIDE)
        .map(|i| {
            let (x, y) = (i % SIDE / size * size, i / SIDE / size * size);
            (0..size).any(|dy| (0..size).any(|dx| at(covered, x + dx, y + dy)))
        })
        .collect();
    dilated(&coarse, (size / 2).max(1))
}

/// Each texel row's leftmost and rightmost texel of `mask`.
fn spans(mask: &Mask) -> Vec<Option<(i32, i32)>> {
    (0..SIDE)
        .map(|y| {
            let xs = (0..SIDE).filter(|&x| at(mask, x, y));
            xs.clone().min().zip(xs.max())
        })
        .collect()
}

/// The share of the square the rows draw: `rows` bands of equal height between `mask`'s top and
/// foot, each from the leftmost to the rightmost texel of the texel rows it meets, every edge
/// [`MARGIN`] texels out (kept within the square).
fn rows_share(mask: &Mask, rows: i32) -> f32 {
    let spans = spans(mask);
    let Some(top) = spans.iter().position(Option::is_some) else {
        return 0.0;
    };
    let foot = spans.iter().rposition(Option::is_some).unwrap_or(top);
    let top = (top as i32 - MARGIN).max(0) as f32;
    let foot = (foot as i32 + 1 + MARGIN).min(SIDE) as f32;
    let height = (foot - top) / rows as f32;
    let mut area = 0.0;
    for r in 0..rows {
        let (y0, y1) = (top + r as f32 * height, top + (r + 1) as f32 * height);
        // The texel rows the band meets, a margin's worth beyond its own edges.
        let first = (y0.floor() as i32 - MARGIN).max(0);
        let last = (y1.ceil() as i32 - 1 + MARGIN).min(SIDE - 1);
        let span = (first..=last)
            .filter_map(|y| spans[y as usize])
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        if let Some((left, right)) = span {
            let left = (left - MARGIN).max(0);
            let right = (right + 1 + MARGIN).min(SIDE);
            area += (right - left) as f32 * height;
        }
    }
    area / (SIDE * SIDE) as f32
}

/// The share of the square `mask`'s box draws, [`MARGIN`] texels out: its one row.
fn box_share(mask: &Mask) -> f32 {
    rows_share(mask, 1)
}

/// The share of the square the convex hull of `mask`'s texels draws, [`MARGIN`] texels out.
fn hull_share(mask: &Mask) -> f32 {
    // Each texel row's two outer corners, the margin out, kept within the square.
    let clamp = |v: i32| v.clamp(0, SIDE) as f32;
    let mut points: Vec<Vec2> = Vec::new();
    for (y, span) in spans(mask).into_iter().enumerate() {
        if let Some((left, right)) = span {
            for py in [y as i32 - MARGIN, y as i32 + 1 + MARGIN] {
                points.push(Vec2::new(clamp(left - MARGIN), clamp(py)));
                points.push(Vec2::new(clamp(right + 1 + MARGIN), clamp(py)));
            }
        }
    }
    if points.len() < 3 {
        return 0.0;
    }
    // Andrew's monotone chain: the lower hull, then the upper.
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup();
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    let mut hull: Vec<Vec2> = Vec::new();
    for upper in [false, true] {
        let start = hull.len();
        let count = points.len();
        for k in 0..count {
            let p = points[if upper { count - 1 - k } else { k }];
            while hull.len() >= start + 2
                && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    let area: f32 = (0..hull.len())
        .map(|i| hull[i].perp_dot(hull[(i + 1) % hull.len()]))
        .sum();
    0.5 * area.abs() / (SIDE * SIDE) as f32
}

/// The texels of the square where a view along `view` can keep a pixel at a level: where one of
/// `frames` reads coverage (`reaches`: every frame's [`reach`] at that level), each read where
/// the draw reads it, the point of the view's plane taken onto that frame's own axes.
fn kept(view: Vec3, frames: &[UVec2], reaches: &[Mask]) -> Mask {
    let (right, up) = frame_axes(view);
    let read: Vec<(Vec3, Vec3, &Mask)> = frames
        .iter()
        .map(|f| {
            let (r, u) = frame_axes(frame_direction(*f));
            (r, u, &reaches[(f.y * FRAMES + f.x) as usize])
        })
        .collect();
    (0..SIDE * SIDE)
        .map(|i| {
            // Four points of the texel, a quarter in from its corners.
            [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)]
                .iter()
                .any(|&(sx, sy)| {
                    let u = ((i % SIDE) as f32 + sx) / SIDE as f32;
                    let v = ((i / SIDE) as f32 + sy) / SIDE as f32;
                    // The point on the view's plane, the sphere's diameter the picture's side.
                    let local = right * (u - 0.5) - up * (v - 0.5);
                    read.iter().any(|&(r, up_n, mask)| {
                        let uv = Vec2::new(local.dot(r), -local.dot(up_n)) + 0.5;
                        let inside = uv.cmpge(Vec2::ZERO).all() && uv.cmple(Vec2::ONE).all();
                        let t = (uv * SIDE as f32).floor().as_ivec2();
                        inside && at(mask, t.x.min(SIDE - 1), t.y.min(SIDE - 1))
                    })
                })
        })
        .collect()
}

/// The shapes' shares round each of `sets`: their mean, and the 8 rows that draw the most.
fn shapes(sets: impl Iterator<Item = Mask>) -> LevelShares {
    let mut out = LevelShares::default();
    let mut count = 0.0;
    for mask in sets {
        let rows8 = rows_share(&mask, 8);
        out.kept += mask.iter().filter(|&&c| c).count() as f32 / mask.len() as f32;
        out.tight_box += box_share(&mask);
        out.rows8 += rows8;
        out.rows4 += rows_share(&mask, 4);
        out.hull += hull_share(&mask);
        out.rows8_worst = out.rows8_worst.max(rows8);
        count += 1.0;
    }
    let count = f32::max(count, 1.0);
    out.kept /= count;
    out.tight_box /= count;
    out.rows8 /= count;
    out.rows4 /= count;
    out.hull /= count;
    out
}

/// What share of its square a kind's pixels need, and what each tighter shape would draw
/// (D-120's step 1), from its atlases' coverage.
pub fn band_shares(atlases: &BakedAtlases) -> BandShares {
    let frames = || (0..FRAMES * FRAMES).map(|f| UVec2::new(f % FRAMES, f / FRAMES));
    let covered: Vec<Mask> = frames()
        .map(|f| {
            (0..FRAME_TEXELS * FRAME_TEXELS)
                .map(|i| {
                    let x = f.x * FRAME_TEXELS + i % FRAME_TEXELS;
                    let y = f.y * FRAME_TEXELS + i / FRAME_TEXELS;
                    atlases.albedo[(y * ATLAS_TEXELS + x) as usize][3] > 0.0
                })
                .collect()
        })
        .collect();
    let share = |mask: &Mask| mask.iter().filter(|&&c| c).count() as f32 / mask.len() as f32;
    let mut shares = BandShares {
        covered: covered.iter().map(share).sum::<f32>() / covered.len() as f32,
        ..BandShares::default()
    };
    // The layout's triangles (`frames_for`): each square of four frames split along its rising
    // diagonal, the view at each half's middle.
    let triangles = || {
        (0..(FRAMES - 1) * (FRAMES - 1)).flat_map(|c| {
            let corner = UVec2::new(c % (FRAMES - 1), c / (FRAMES - 1));
            let at = move |dx: u32, dy: u32| corner + UVec2::new(dx, dy);
            let view = move |t: f32| direction((corner.as_vec2() + t + 0.5) / FRAMES as f32);
            [
                (view(1.0 / 3.0), [at(0, 0), at(1, 0), at(0, 1)]),
                (view(2.0 / 3.0), [at(1, 1), at(0, 1), at(1, 0)]),
            ]
        })
    };
    let beside = |f: UVec2| -> Vec<UVec2> {
        (-1i32..=1)
            .flat_map(|dy| (-1i32..=1).map(move |dx| f.as_ivec2() + IVec2::new(dx, dy)))
            .filter(|n| n.cmpge(IVec2::ZERO).all() && n.cmplt(IVec2::splat(FRAMES as i32)).all())
            .map(|n| n.as_uvec2())
            .collect()
    };
    for level in 0..LEVELS {
        let reaches: Vec<Mask> = covered.iter().map(|c| reach(c, level)).collect();
        shares.own[level] = shapes(frames().map(|f| kept(frame_direction(f), &[f], &reaches)));
        shares.triangle[level] =
            shapes(triangles().map(|(view, three)| kept(view, &three, &reaches)));
        shares.around[level] =
            shapes(frames().map(|f| kept(frame_direction(f), &beside(f), &reaches)));
    }
    shares
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Atlases whose every frame covers the texels `covers` says (x and y from the frame's
    /// middle, in frame sides, -0.5 to 0.5).
    fn atlases(covers: impl Fn(f32, f32) -> bool) -> BakedAtlases {
        let side = ATLAS_TEXELS as usize;
        let texel =
            |v: usize| ((v % FRAME_TEXELS as usize) as f32 + 0.5) / FRAME_TEXELS as f32 - 0.5;
        let albedo = (0..side * side)
            .map(|i| {
                if covers(texel(i % side), texel(i / side)) {
                    [1.0; 4]
                } else {
                    [0.0; 4]
                }
            })
            .collect();
        BakedAtlases {
            albedo,
            normal: vec![[0.0; 4]; side * side],
            fresnel: vec![0.0; side * side],
        }
    }

    #[test]
    fn nothing_baked_needs_nothing_drawn() {
        let shares = band_shares(&atlases(|_, _| false));
        assert_eq!(shares, BandShares::default());
    }

    #[test]
    fn a_full_frame_needs_its_whole_square() {
        let shares = band_shares(&atlases(|_, _| true));
        assert!((shares.covered - 1.0).abs() < 1e-6);
        // A frame alone and a frame with its neighbours fill the square. (From a triangle's
        // middle the three pictures are turned and their corners leave the square's bare.)
        for level in shares.own.iter().chain(&shares.around) {
            let all = [
                level.kept,
                level.tight_box,
                level.rows8,
                level.rows4,
                level.hull,
            ];
            assert!(all.iter().all(|s| (s - 1.0).abs() < 1e-4), "{level:?}");
        }
    }

    #[test]
    fn a_ball_fills_a_disc_and_its_rows_come_close() {
        // A sphere looks the same from every frame: a disc of 0.4 of the side in radius.
        let shares = band_shares(&atlases(|x, y| x * x + y * y < 0.4 * 0.4));
        let disc = std::f32::consts::PI * 0.4 * 0.4;
        assert!((shares.covered - disc).abs() < 0.01, "{}", shares.covered);
        // A frame alone: the disc and the ring a bilinear read reaches. The hull is under the
        // rows, the rows under the box.
        let own = shares.own[0];
        assert!(own.kept > disc && own.kept < disc + 0.08, "{own:?}");
        assert!(
            own.hull >= own.kept && own.hull <= own.rows8 + 1e-4,
            "{own:?}"
        );
        assert!(
            own.rows8 <= own.rows4 + 1e-4 && own.rows4 <= own.tight_box + 1e-4,
            "{own:?}"
        );
        assert!(own.rows8 < 0.9 * own.tight_box, "{own:?}");
        // A coarser level reaches further: every shape grows with it.
        for pair in shares.own.windows(2) {
            assert!(
                pair[1].kept >= pair[0].kept && pair[1].rows8 >= pair[0].rows8,
                "{pair:?}"
            );
        }
        // Read from beside, a frame's disc is stretched: three frames from their triangle's
        // middle need more than one alone, a frame with its eight neighbours more again.
        let (triangle, around) = (shares.triangle[0], shares.around[0]);
        assert!(
            triangle.kept > own.kept && around.kept > triangle.kept,
            "{triangle:?} {around:?}"
        );
        assert!(around.kept < 1.5 * own.kept, "{around:?}");
    }

    #[test]
    fn a_pole_is_thin_from_the_side_and_its_rows_follow_it() {
        // A thin upright bar in every frame's picture.
        let shares = band_shares(&atlases(|x, _| x.abs() < 0.05));
        assert!((shares.covered - 0.1).abs() < 0.02, "{}", shares.covered);
        // A frame alone: the bar and its margins.
        let own = shares.own[0];
        assert!(own.rows8 < 0.25 && own.rows8 >= own.kept - 1e-4, "{own:?}");
        // Beside it in the layout a frame's picture is turned, the more towards the zenith, so
        // the set kept is wider than the bar; the rows still draw well under the square.
        let around = shares.around[0];
        assert!(
            around.rows8 < 0.7 && around.rows8 >= around.kept - 1e-4,
            "{around:?}"
        );
        assert!(around.kept > own.kept, "{around:?}");
    }

    #[test]
    fn rows_hold_every_texel_they_are_fitted_to() {
        // A lopsided shape: a crown to one side over a trunk.
        let mask: Mask = (0..SIDE * SIDE)
            .map(|i| {
                let (x, y) = (i % SIDE, i / SIDE);
                (y < 30 && (x - 40).pow(2) + (y - 16).pow(2) < 196)
                    || (y >= 30 && (30..34).contains(&x))
            })
            .collect();
        let kept = mask.iter().filter(|&&c| c).count() as f32 / mask.len() as f32;
        for rows in [8, 4, 1] {
            assert!(rows_share(&mask, rows) >= kept, "{rows}");
        }
        assert!(rows_share(&mask, 8) < rows_share(&mask, 4));
        assert!(rows_share(&mask, 4) < rows_share(&mask, 1));
        assert!(hull_share(&mask) >= kept);
        assert!(hull_share(&mask) <= box_share(&mask));
    }
}
