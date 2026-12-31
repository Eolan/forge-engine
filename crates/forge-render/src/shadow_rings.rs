//! The sun's shadow rings (D-108, step 1): shadow without rays.
//!
//! Five square maps round the camera, each four times wider than the one inside it, 2048 texels
//! a side, on the light's plane. Each ring is a cache of 8 × 8 tiles of the world as the sun sees
//! it: a tile of the image holds the key of the world tile it was drawn from, and a frame draws
//! the tiles whose key is not the one its place in the ring asks for. The ring's place is a pure
//! function of where the camera is now, so nothing here remembers where the camera was.
//!
//! This file is the part that needs no GPU: which tiles to draw, which rectangles that takes, and
//! the matrices of each. [`crate::MeshletRenderer`] records the passes.
//!
//! - **The static layer** holds the casters that stay. Its tiles wrap: a world tile keeps its
//!   place in the image while the ring moves over it.
//! - **The composed layer** is what the shading samples: the static layer copied unwrapped, with
//!   the movers drawn over it.

use glam::{DVec3, Mat4};

/// Rings, finest first.
pub const RING_COUNT: usize = 5;
/// Texels along a side of a ring's map.
pub const RING_TEXELS: u32 = 2048;
/// Tiles along a side of a ring.
pub const RING_TILES: i64 = 8;
/// Texels along a side of a tile.
pub const TILE_TEXELS: u32 = RING_TEXELS / RING_TILES as u32;
/// The finest ring's side, metres; each next one is four times wider.
pub const FINEST_RING_METRES: f64 = 16.0;
/// Half the depth a ring holds along the sun, metres.
pub const DEPTH_HALF_RANGE: f64 = 4096.0;
/// A ring's depth range sits on multiples of this along the sun, metres, so that it stays put
/// while the camera moves; the ring is drawn again when it has to change.
pub const DEPTH_STEP: f64 = 1024.0;
/// How far the sun may turn from a ring's before the ring is drawn again, radians: 0.1° for the
/// finest, doubling with each ring, whose texels grow faster than that. A far ring's redraw costs
/// the most and shows the least.
pub const SUN_TURN_LIMIT: [f64; RING_COUNT] = [
    0.1 * std::f64::consts::PI / 180.0,
    0.2 * std::f64::consts::PI / 180.0,
    0.4 * std::f64::consts::PI / 180.0,
    0.8 * std::f64::consts::PI / 180.0,
    1.6 * std::f64::consts::PI / 180.0,
];
/// Every how many frames a ring's movers are drawn: the far ones less often.
pub const MOVER_PERIOD: [u64; RING_COUNT] = [1, 2, 2, 4, 8];
/// The levels of the heights seen from above (D-108 step 6): the rings' tiles, their axis straight
/// up, the static casters' highest point in each texel.
pub const HEIGHT_LEVELS: usize = 2;
/// Their sides, metres: 25 cm a texel round the camera, and 1 m.
pub const HEIGHT_WIDTHS: [f64; HEIGHT_LEVELS] = [512.0, 2048.0];
/// The side of the plants' tops seen from above (#418), metres: one level, 25 cm a texel as the
/// heights' fine one. Past it a march meets no crown.
pub const CROWN_WIDTH: f64 = 512.0;

/// The light's axes: `sun` towards the sun, `right` and `up` across it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunAxes {
    /// Across the sun.
    pub right: DVec3,
    /// Across the sun and `right`.
    pub up: DVec3,
    /// Towards the sun, unit.
    pub sun: DVec3,
}

impl SunAxes {
    /// The axes of a sun in direction `sun` (need not be unit).
    pub fn new(sun: DVec3) -> Self {
        let sun = sun.normalize();
        let helper = if sun.y.abs() < 0.99 {
            DVec3::Y
        } else {
            DVec3::X
        };
        let right = helper.cross(sun).normalize();
        let up = sun.cross(right);
        Self { right, up, sun }
    }
}

/// A rectangle of a ring's tiles: `x`, `y` in the image's tile slots, `w`, `h` tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotRect {
    /// First slot across.
    pub x: u32,
    /// First slot down.
    pub y: u32,
    /// Tiles across.
    pub w: u32,
    /// Tiles down.
    pub h: u32,
}

/// The movers as a frame finds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingMovers {
    /// None in the scene.
    None,
    /// There, standing as they stood last frame.
    Standing,
    /// There, and some have moved.
    Moving,
}

/// One rectangle of the static layer to draw this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingDraw {
    /// The ring.
    pub ring: usize,
    /// Its slots in the image.
    pub rect: SlotRect,
    /// The world tile of its first slot, on the light's plane.
    pub tile: [i64; 2],
}

/// One copy of the unwrapping, in texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComposeCopy {
    /// Where it starts in the static layer.
    pub from: [u32; 2],
    /// Where it lands in the composed layer.
    pub to: [u32; 2],
    /// Its size.
    pub size: [u32; 2],
}

/// What a frame draws of the rings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RingPlan {
    /// The static layer's rectangles, near rings first.
    pub draws: Vec<RingDraw>,
    /// Per ring, the tiles of its composed layer to lay again from the static one (a bit per
    /// tile, `y * RING_TILES + x`, the window's first tile at 0; all of them when it moved).
    pub compose: [u64; RING_COUNT],
    /// The rings whose movers are drawn over that.
    pub movers: [bool; RING_COUNT],
}

/// One ring's state.
#[derive(Clone, Debug)]
pub struct Ring {
    width: f64,
    axes: Option<SunAxes>,
    /// The middle of the depth it holds, along the sun, metres.
    depth_centre: f64,
    /// Its first world tile on each axis: the ring covers `window .. window + RING_TILES`.
    window: [i64; 2],
    /// Which slot a world tile takes: `(tile − base) mod RING_TILES`.
    base: [i64; 2],
    /// Per slot (`y * RING_TILES + x`), the world tile it holds.
    keys: [Option<[i64; 2]>; (RING_TILES * RING_TILES) as usize],
    /// Per slot, a bit when what it holds has changed in the world.
    stale: u64,
    /// Whether its composed layer has been laid at all.
    composed: bool,
    /// The whole composed layer is to be laid again: the window moved, or the ring was drawn.
    full: bool,
    /// Tiles of the composed layer to lay again, as [`RingPlan::compose`].
    pending: u64,
    /// Tiles of the composed layer that movers have left or entered since it was laid there.
    mover_pending: u64,
}

impl Ring {
    fn new(index: usize) -> Self {
        Self::of_width(FINEST_RING_METRES * 4.0_f64.powi(index as i32))
    }

    fn of_width(width: f64) -> Self {
        Self {
            width,
            axes: None,
            depth_centre: 0.0,
            window: [0; 2],
            base: [0; 2],
            keys: [None; (RING_TILES * RING_TILES) as usize],
            stale: 0,
            composed: false,
            full: false,
            pending: 0,
            mover_pending: 0,
        }
    }

    /// The ring's side, metres.
    pub fn width(&self) -> f64 {
        self.width
    }

    /// Metres a tile.
    pub fn tile_metres(&self) -> f64 {
        self.width / RING_TILES as f64
    }

    /// Two opposite corners, on the light's plane through the world's origin, of the `size`
    /// tiles from world tile `first`; `None` before the ring is drawn.
    pub fn tiles_corners(&self, first: [i64; 2], size: [u32; 2]) -> Option<[DVec3; 2]> {
        let axes = self.axes?;
        let t = self.tile_metres();
        let at = |u: i64, v: i64| axes.right * (u as f64 * t) + axes.up * (v as f64 * t);
        Some([
            at(first[0], first[1]),
            at(first[0] + i64::from(size[0]), first[1] + i64::from(size[1])),
        ])
    }

    /// The slots of the tiles the ground between `a` and `b` lies on (two corners, as
    /// [`Self::tiles_corners`] gives them) and of `grow` tiles more all round, those the current
    /// window holds; none before the ring is drawn. What is made again for a tile and reads
    /// across its edge is made again for these (the closed crowns' pyramid, D-124).
    pub fn slots_round(&self, a: DVec3, b: DVec3, grow: i64) -> Vec<[u32; 2]> {
        let Some(axes) = self.axes else {
            return Vec::new();
        };
        let t = self.tile_metres();
        let span = |axis: DVec3| {
            let (p, q) = (a.dot(axis) / t, b.dot(axis) / t);
            (
                p.min(q).round() as i64 - grow,
                p.max(q).round() as i64 + grow,
            )
        };
        let (u, v) = (span(axes.right), span(axes.up));
        let held = |axis: usize, tile: i64| {
            (self.window[axis]..self.window[axis] + RING_TILES).contains(&tile)
        };
        let mut slots = Vec::new();
        for tile_v in v.0..v.1 {
            for tile_u in u.0..u.1 {
                if held(0, tile_u) && held(1, tile_v) {
                    slots.push([
                        (tile_u - self.base[0]).rem_euclid(RING_TILES) as u32,
                        (tile_v - self.base[1]).rem_euclid(RING_TILES) as u32,
                    ]);
                }
            }
        }
        slots
    }

    /// Metres a texel.
    pub fn texel(&self) -> f64 {
        self.width / f64::from(RING_TEXELS)
    }

    /// Whether it has been drawn at all: a ring that has not casts nothing yet.
    pub fn ready(&self) -> bool {
        self.axes.is_some()
    }

    /// Its axes, once drawn.
    pub fn axes(&self) -> Option<SunAxes> {
        self.axes
    }

    /// Its first world tile on each axis.
    pub fn window(&self) -> [i64; 2] {
        self.window
    }

    fn window_for(&self, camera: DVec3, axes: SunAxes) -> [i64; 2] {
        let tile = self.tile_metres();
        [
            (camera.dot(axes.right) / tile).floor() as i64 - RING_TILES / 2,
            (camera.dot(axes.up) / tile).floor() as i64 - RING_TILES / 2,
        ]
    }

    fn depth_centre_for(camera: DVec3, axes: SunAxes) -> f64 {
        (camera.dot(axes.sun) / DEPTH_STEP).round() * DEPTH_STEP
    }

    /// The world tile slot `s` holds on an axis, in the current window.
    fn slot_tile(&self, axis: usize, s: i64) -> i64 {
        self.window[axis] + (self.base[axis] + s - self.window[axis]).rem_euclid(RING_TILES)
    }

    /// The tiles of `mask` (a bit per slot) as rectangles, each contiguous in the world.
    fn rectangles(&self, mut mask: u64) -> Vec<SlotRect> {
        let n = RING_TILES as u32;
        let bit = |x: u32, y: u32| 1u64 << (y * n + x);
        let mut out = Vec::new();
        while mask != 0 {
            let first = mask.trailing_zeros();
            let (x, y) = (first % n, first / n);
            let mut w = 1;
            while x + w < n
                && mask & bit(x + w, y) != 0
                && self.slot_tile(0, i64::from(x + w))
                    == self.slot_tile(0, i64::from(x)) + i64::from(w)
            {
                w += 1;
            }
            let mut h = 1;
            'rows: while y + h < n
                && self.slot_tile(1, i64::from(y + h))
                    == self.slot_tile(1, i64::from(y)) + i64::from(h)
            {
                for i in 0..w {
                    if mask & bit(x + i, y + h) == 0 {
                        break 'rows;
                    }
                }
                h += 1;
            }
            for b in 0..h {
                for a in 0..w {
                    mask &= !bit(x + a, y + b);
                }
            }
            out.push(SlotRect { x, y, w, h });
        }
        out
    }

    fn draw_of(&self, ring: usize, rect: SlotRect) -> RingDraw {
        RingDraw {
            ring,
            rect,
            tile: [
                self.slot_tile(0, i64::from(rect.x)),
                self.slot_tile(1, i64::from(rect.y)),
            ],
        }
    }

    /// The slots whose key is not the one this window asks for.
    fn missing(&self) -> u64 {
        let mut mask = 0u64;
        for y in 0..RING_TILES {
            for x in 0..RING_TILES {
                let wanted = [self.slot_tile(0, x), self.slot_tile(1, y)];
                if self.keys[(y * RING_TILES + x) as usize] != Some(wanted) {
                    mask |= 1 << (y * RING_TILES + x);
                }
            }
        }
        mask
    }

    fn settle_keys(&mut self, mask: u64) {
        for y in 0..RING_TILES {
            for x in 0..RING_TILES {
                let at = y * RING_TILES + x;
                if mask & (1 << at) != 0 {
                    self.keys[at as usize] = Some([self.slot_tile(0, x), self.slot_tile(1, y)]);
                    self.stale &= !(1 << at);
                }
            }
        }
    }

    /// Takes a new sun, depth and window, with the whole ring to draw as one rectangle.
    fn start_over(&mut self, ring: usize, axes: SunAxes, depth: f64, window: [i64; 2]) -> RingDraw {
        self.axes = Some(axes);
        self.depth_centre = depth;
        self.window = window;
        self.base = window;
        self.settle_keys(u64::MAX);
        self.full = true;
        self.draw_of(
            ring,
            SlotRect {
                x: 0,
                y: 0,
                w: RING_TILES as u32,
                h: RING_TILES as u32,
            },
        )
    }

    /// The composed layer's tile that slot (`x`, `y`) of the static layer shows.
    fn composed_bit(&self, x: i64, y: i64) -> u64 {
        let (cx, cy) = (
            self.slot_tile(0, x) - self.window[0],
            self.slot_tile(1, y) - self.window[1],
        );
        1 << (cy * RING_TILES + cx)
    }

    /// The tiles of the composed layer that the spheres `movers` cover along the sun.
    fn movers_cover(&self, movers: &[(DVec3, f64)]) -> u64 {
        let Some(axes) = self.axes else {
            return 0;
        };
        let t = self.tile_metres();
        let tile = |x: f64| (x / t).floor() as i64;
        let mut mask = 0u64;
        // A mover under two texels across leaves no shadow worth laying a tile for.
        let least = self.texel();
        for &(center, radius) in movers {
            if radius < least.min(0.5) || radius <= 0.0 {
                continue;
            }
            let (u, v) = (center.dot(axes.right), center.dot(axes.up));
            let x0 = (tile(u - radius) - self.window[0]).max(0);
            let x1 = (tile(u + radius) - self.window[0]).min(RING_TILES - 1);
            let y0 = (tile(v - radius) - self.window[1]).max(0);
            let y1 = (tile(v + radius) - self.window[1]).min(RING_TILES - 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    mask |= 1 << (y * RING_TILES + x);
                }
            }
        }
        mask
    }

    /// The bounding rectangle of `tiles` of the composed layer: (first x, first y, width, height).
    pub fn tiles_bounds(tiles: u64) -> [u32; 4] {
        let n = RING_TILES as u32;
        let (mut x0, mut y0, mut x1, mut y1) = (n, n, 0, 0);
        for y in 0..n {
            for x in 0..n {
                if tiles & (1 << (y * n + x)) != 0 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
    }

    /// The copies that lay `tiles` of the composed layer from the wrapped static layer, the
    /// window's first world tile at the image's corner.
    pub fn compose_copies(&self, tiles: u64) -> Vec<ComposeCopy> {
        if tiles != u64::MAX {
            let mut out = Vec::new();
            for cy in 0..RING_TILES {
                for cx in 0..RING_TILES {
                    if tiles & (1 << (cy * RING_TILES + cx)) == 0 {
                        continue;
                    }
                    let sx = (self.window[0] + cx - self.base[0]).rem_euclid(RING_TILES) as u32;
                    let sy = (self.window[1] + cy - self.base[1]).rem_euclid(RING_TILES) as u32;
                    out.push(ComposeCopy {
                        from: [sx * TILE_TEXELS, sy * TILE_TEXELS],
                        to: [cx as u32 * TILE_TEXELS, cy as u32 * TILE_TEXELS],
                        size: [TILE_TEXELS, TILE_TEXELS],
                    });
                }
            }
            return out;
        }
        let split = |axis: usize| -> Vec<(u32, u32, u32)> {
            let first = (self.window[axis] - self.base[axis]).rem_euclid(RING_TILES) as u32;
            let n = RING_TILES as u32;
            if first == 0 {
                vec![(0, 0, n)]
            } else {
                vec![(first, 0, n - first), (0, n - first, first)]
            }
        };
        let mut out = Vec::new();
        for &(sy, dy, h) in &split(1) {
            for &(sx, dx, w) in &split(0) {
                out.push(ComposeCopy {
                    from: [sx * TILE_TEXELS, sy * TILE_TEXELS],
                    to: [dx * TILE_TEXELS, dy * TILE_TEXELS],
                    size: [w * TILE_TEXELS, h * TILE_TEXELS],
                });
            }
        }
        out
    }

    /// From a point relative to `camera` to the clip space of `tiles` of this ring (first world
    /// tile `tile`): x and y over the rectangle, z the height along the sun in the ring's depth
    /// range, greater towards the sun.
    pub fn clip_from_relative(&self, camera: DVec3, tile: [i64; 2], tiles: [u32; 2]) -> Mat4 {
        let axes = self.axes.expect("a ring is drawn after it has its axes");
        let t = self.tile_metres();
        let (w, h) = (f64::from(tiles[0]) * t, f64::from(tiles[1]) * t);
        let u = camera.dot(axes.right) - tile[0] as f64 * t;
        let v = camera.dot(axes.up) - tile[1] as f64 * t;
        let range = 2.0 * DEPTH_HALF_RANGE;
        let z = (camera.dot(axes.sun) - (self.depth_centre - DEPTH_HALF_RANGE)) / range;
        Mat4::from_cols_array(&[
            (axes.right.x * 2.0 / w) as f32,
            (axes.up.x * 2.0 / h) as f32,
            (axes.sun.x / range) as f32,
            0.0,
            (axes.right.y * 2.0 / w) as f32,
            (axes.up.y * 2.0 / h) as f32,
            (axes.sun.y / range) as f32,
            0.0,
            (axes.right.z * 2.0 / w) as f32,
            (axes.up.z * 2.0 / h) as f32,
            (axes.sun.z / range) as f32,
            0.0,
            (u * 2.0 / w - 1.0) as f32,
            (v * 2.0 / h - 1.0) as f32,
            z as f32,
            1.0,
        ])
    }

    /// The side planes of `tiles` of this ring, relative to `camera`: what can cast into that
    /// rectangle along the sun lies between them. The last two never reject.
    pub fn planes(&self, camera: DVec3, tile: [i64; 2], tiles: [u32; 2]) -> [[f32; 4]; 6] {
        let axes = self.axes.expect("a ring is drawn after it has its axes");
        let t = self.tile_metres();
        let (w, h) = (f64::from(tiles[0]) * t, f64::from(tiles[1]) * t);
        let u = camera.dot(axes.right) - tile[0] as f64 * t;
        let v = camera.dot(axes.up) - tile[1] as f64 * t;
        let plane = |n: DVec3, d: f64| [n.x as f32, n.y as f32, n.z as f32, d as f32];
        [
            plane(axes.right, u),
            plane(-axes.right, w - u),
            plane(axes.up, v),
            plane(-axes.up, h - v),
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    /// What a march reads of this level of the heights (D-108 step 6) in a frame whose camera is
    /// at `camera`: its wrapped static layer `image`, which holds no movers and needs no copy.
    /// The level's axes are the world's (`SunAxes::new(DVec3::Y)`: z across the image, x down it).
    pub fn heights(&self, camera: DVec3, image: u32) -> GpuHeightLevel {
        let Some(axes) = self.axes else {
            return GpuHeightLevel::none();
        };
        let t = self.tile_metres();
        let wrap = |axis: usize| {
            ((self.window[axis] - self.base[axis]).rem_euclid(RING_TILES) as f64 * t) as f32
        };
        GpuHeightLevel {
            window: [
                (camera.dot(axes.right) - self.window[0] as f64 * t) as f32,
                (camera.dot(axes.up) - self.window[1] as f64 * t) as f32,
            ],
            wrap: [wrap(0), wrap(1)],
            bottom: (camera.dot(axes.sun) - (self.depth_centre - DEPTH_HALF_RANGE)) as f32,
            texel: self.texel() as f32,
            width: self.width as f32,
            image,
        }
    }

    /// What the shading reads of this ring in a frame whose camera is at `camera`.
    pub fn sampling(&self, camera: DVec3, image: u32) -> GpuShadowRing {
        let Some(axes) = self.axes.filter(|_| self.composed) else {
            return GpuShadowRing::none();
        };
        let t = self.tile_metres();
        let range = 2.0 * DEPTH_HALF_RANGE;
        let axis = |a: DVec3, w: f64| [a.x as f32, a.y as f32, a.z as f32, w as f32];
        GpuShadowRing {
            axis_u: axis(
                axes.right,
                camera.dot(axes.right) - self.window[0] as f64 * t,
            ),
            axis_v: axis(axes.up, camera.dot(axes.up) - self.window[1] as f64 * t),
            axis_s: axis(
                axes.sun,
                camera.dot(axes.sun) - (self.depth_centre - DEPTH_HALF_RANGE),
            ),
            texel: self.texel() as f32,
            inv_width: (1.0 / self.width) as f32,
            inv_range: (1.0 / range) as f32,
            image,
        }
    }
}

/// Mirrors `ShadowRing` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuShadowRing {
    /// `right`, and what to add to a relative point's dot with it to get metres across the ring.
    pub axis_u: [f32; 4],
    /// The same for `up`.
    pub axis_v: [f32; 4],
    /// The same for `sun`, from the bottom of the depth range.
    pub axis_s: [f32; 4],
    /// Metres a texel.
    pub texel: f32,
    /// 1 / the ring's side.
    pub inv_width: f32,
    /// 1 / the depth range.
    pub inv_range: f32,
    /// Sampled index of its composed layer, or `u32::MAX`: not ready.
    pub image: u32,
}

impl GpuShadowRing {
    /// A ring not to read.
    pub fn none() -> Self {
        Self {
            axis_u: [0.0; 4],
            axis_v: [0.0; 4],
            axis_s: [0.0; 4],
            texel: 1.0,
            inv_width: 1.0,
            inv_range: 1.0,
            image: u32::MAX,
        }
    }
}

/// Mirrors `HeightLevel` in `heights.slang`: one level of the heights seen from above.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuHeightLevel {
    /// Metres to add to a relative point's (z, x) for its place across the level's window.
    pub window: [f32; 2],
    /// Metres to add to that place for its place in the wrapped image.
    pub wrap: [f32; 2],
    /// Metres to add to a relative point's y for its height over the bottom of the level's range.
    pub bottom: f32,
    /// Metres a texel.
    pub texel: f32,
    /// The level's side, metres.
    pub width: f32,
    /// Sampled index of its image, or `u32::MAX`: not drawn.
    pub image: u32,
}

impl GpuHeightLevel {
    /// A level not to read.
    pub fn none() -> Self {
        Self {
            window: [0.0; 2],
            wrap: [0.0; 2],
            bottom: 0.0,
            texel: 1.0,
            width: 1.0,
            image: u32::MAX,
        }
    }
}

/// Mirrors `HeightSet` in `heights.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuHeightSet {
    /// The levels, finest first.
    pub levels: [GpuHeightLevel; HEIGHT_LEVELS],
    /// The plants' tops (#418), one level, or a level not to read.
    pub crowns: GpuHeightLevel,
    /// The plants' undersides (D-123): the same level drawn from below, its lowest leaf in each
    /// texel, which the closing reads; or a level not to read.
    pub undersides: GpuHeightLevel,
    /// The metres of height an image's 0 to 1 hold.
    pub range: f32,
    /// The share of a plant's height past a shrub's that stands clear under its crown.
    pub crown_clear: f32,
    /// What a crown stops of the light through it: an extinction, per metre.
    pub crown_density: f32,
    /// The share of the sun's light on a crown that leaves it towards what stands under it.
    pub crown_through: f32,
    /// The crowns closed (D-123): the sampled image a march from outside a crown reads, laid out
    /// as `crowns`, a crown's top and its underside in metres over `closed_floor`; `u32::MAX`:
    /// the crowns as #418 took them, for every march.
    pub closed: u32,
    /// Metres to add to the closed crowns' values for a height relative to the camera.
    pub closed_floor: f32,
    /// The device address of the tiles' highest points and the frame's ceiling
    /// ([`HEIGHT_TOPS_FLOATS`] floats, D-123); 0: every direction marches its whole reach.
    pub tops: u64,
    /// What a closed crown stops of the light through it: an extinction, per metre (#474).
    pub closed_density: f32,
    /// The closed crowns' pyramid (D-124): sampled, each texel of a level the highest top and the
    /// lowest underside of the four under it; `u32::MAX`: none, and no march walks.
    pub closed_pyramid: u32,
    /// The two levels' pyramids of highest points (D-124), sampled; `u32::MAX`: none.
    pub pyramids: [u32; HEIGHT_LEVELS],
}

/// Levels of a pyramid of highest points (D-124): from two of its level's texels a side to
/// sixty-four, a quarter of a tile. A tile's own highest point is kept apart
/// ([`GpuHeightSet::tops`]).
pub const PYRAMID_MIPS: u32 = 6;

/// Floats a level's tiles' highest points take (`HEIGHT_TOPS` in `heights.slang`): one a tile.
pub const HEIGHT_TOPS: usize = (RING_TILES * RING_TILES) as usize;
/// Floats of [`GpuHeightSet::tops`]: the two levels' tiles', the crowns', and the frame's
/// ceiling, the height nothing in them stands over.
pub const HEIGHT_TOPS_FLOATS: usize = (HEIGHT_LEVELS + 1) * HEIGHT_TOPS + 1;
/// Texels round a drawn tile whose closed crowns change with it (D-123): the closing looks four
/// texels across a texel (`CROWN_CLOSED` in `height_prepare.slang`, a metre at 25 cm a texel),
/// and a window's outermost texel, which no reader takes, is read once the window has moved on.
pub const CLOSE_BORDER: u32 = 5;

/// The filter's settings (`r.shadows.*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingFilter {
    /// Taps of the blocker search.
    pub search_taps: u32,
    /// Taps of the filter.
    pub filter_taps: u32,
    /// The widest filter's radius, texels.
    pub max_radius: f32,
    /// How far the search looks along the sun for the widest penumbra, metres.
    pub search_reach: f32,
    /// Depth bias, texels.
    pub bias: f32,
    /// Normal offset, texels.
    pub normal_offset: f32,
    /// Steps of the contact march through the depth buffer; 0: none.
    pub contact_steps: u32,
    /// How far it goes, the ring's texels.
    pub contact_reach: f32,
    /// How far behind what the depth buffer shows a step still counts as blocked, metres.
    pub contact_thickness: f32,
    /// How far from the camera it goes on, metres.
    pub contact_far: f32,
}

impl Default for RingFilter {
    fn default() -> Self {
        Self {
            search_taps: 12,
            filter_taps: 12,
            max_radius: 24.0,
            search_reach: 64.0,
            bias: 1.5,
            normal_offset: 2.0,
            contact_steps: 0,
            contact_reach: 3.0,
            contact_thickness: 0.25,
            contact_far: 100.0,
        }
    }
}

/// Mirrors `RingSet` in `meshlet.slang`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuRingSet {
    /// The rings, finest first.
    pub rings: [GpuShadowRing; RING_COUNT],
    /// The tangent of the sun's angular radius.
    pub tan_radius: f32,
    /// See [`RingFilter`].
    pub search_taps: u32,
    /// See [`RingFilter`].
    pub filter_taps: u32,
    /// See [`RingFilter`].
    pub max_radius: f32,
    /// See [`RingFilter`].
    pub search_reach: f32,
    /// See [`RingFilter`].
    pub bias: f32,
    /// See [`RingFilter`].
    pub normal_offset: f32,
    /// See [`RingFilter`].
    pub contact_steps: u32,
    /// See [`RingFilter`].
    pub contact_reach: f32,
    /// See [`RingFilter`].
    pub contact_thickness: f32,
    /// See [`RingFilter`].
    pub contact_far: f32,
}

/// The rings' caches.
#[derive(Clone, Debug)]
pub struct RingCache {
    rings: Vec<Ring>,
    /// The next tile to draw again when a frame asks for it, of all the rings' tiles.
    refresh_next: usize,
}

impl Default for RingCache {
    fn default() -> Self {
        Self::new()
    }
}

impl RingCache {
    /// Rings not drawn yet.
    pub fn new() -> Self {
        Self {
            rings: (0..RING_COUNT).map(Ring::new).collect(),
            refresh_next: 0,
        }
    }

    /// The levels of the heights seen from above (D-108 step 6), not drawn yet: planned as rings
    /// under a sun straight up ([`Self::plan`] with `DVec3::Y` and no movers), which never turns.
    pub fn heights() -> Self {
        Self {
            rings: HEIGHT_WIDTHS.into_iter().map(Ring::of_width).collect(),
            refresh_next: 0,
        }
    }

    /// The plants' tops seen from above (#418), not drawn yet: one level, planned as the heights.
    pub fn crowns() -> Self {
        Self {
            rings: vec![Ring::of_width(CROWN_WIDTH)],
            refresh_next: 0,
        }
    }

    /// How many rings it holds.
    pub fn count(&self) -> usize {
        self.rings.len()
    }

    /// Ring `index`.
    pub fn ring(&self, index: usize) -> &Ring {
        &self.rings[index]
    }

    /// Forgets everything: the next frame draws every ring.
    pub fn clear(&mut self) {
        for ring in &mut self.rings {
            *ring = Ring::of_width(ring.width);
        }
        self.refresh_next = 0;
    }

    /// Marks what the world changed: the tiles the sphere covers along the sun, of every ring.
    /// What the sun sees of a caster lies under its own footprint on the light's plane, so
    /// nothing else can have changed. A marked tile keeps its picture until its turn.
    pub fn mark_changed(&mut self, center: DVec3, radius: f64) {
        for ring in &mut self.rings {
            let Some(axes) = ring.axes else {
                continue;
            };
            let t = ring.tile_metres();
            let (u, v) = (center.dot(axes.right), center.dot(axes.up));
            let tile = |x: f64| (x / t).floor() as i64;
            let [wx, wy] = ring.window;
            for ty in tile(v - radius).max(wy)..=tile(v + radius).min(wy + RING_TILES - 1) {
                for tx in tile(u - radius).max(wx)..=tile(u + radius).min(wx + RING_TILES - 1) {
                    let slot_x = (tx - ring.base[0]).rem_euclid(RING_TILES);
                    let slot_y = (ty - ring.base[1]).rem_euclid(RING_TILES);
                    ring.stale |= 1 << (slot_y * RING_TILES + slot_x);
                }
            }
        }
    }

    /// This frame's work: which rectangles of the static layer to draw (at most `budget` for
    /// moves and changes, more for a ring that has nothing at all to show yet), what to compose
    /// and over which rings to draw the movers. `moved` holds a bounding sphere for where each
    /// mover that moved since the last frame stood and for where it stands.
    ///
    /// With `refresh`, a tile a frame is drawn again in turn: cluster pages that came in since it
    /// was drawn name no tile.
    #[allow(clippy::too_many_arguments)]
    pub fn plan(
        &mut self,
        camera: DVec3,
        sun: DVec3,
        budget: usize,
        movers: RingMovers,
        moved: &[(DVec3, f64)],
        frame: u64,
        refresh: bool,
    ) -> RingPlan {
        let now = SunAxes::new(sun);
        let mut plan = RingPlan::default();
        let mut left = budget;
        // One ring a frame takes a new sun or depth range: the one furthest past its limit, the
        // nearest of those as far. Near rings first would starve the far ones under a sun that
        // keeps turning.
        let mut furthest: Option<(usize, f64)> = None;
        for (index, ring) in self.rings.iter().enumerate() {
            let Some(axes) = ring.axes else {
                continue;
            };
            let moved_depth = Ring::depth_centre_for(camera, axes) != ring.depth_centre;
            let off = axes.sun.dot(now.sun).clamp(-1.0, 1.0).acos() / SUN_TURN_LIMIT[index];
            if off <= 1.0 && !moved_depth {
                continue;
            }
            let off = off + if moved_depth { 1e6 } else { 0.0 };
            if furthest.is_none_or(|(_, most)| off > most) {
                furthest = Some((index, off));
            }
        }
        let redraw = furthest.map(|(index, _)| index);
        for (index, ring) in self.rings.iter_mut().enumerate() {
            let Some(axes) = ring.axes else {
                let window = ring.window_for(camera, now);
                let depth = Ring::depth_centre_for(camera, now);
                plan.draws.push(ring.start_over(index, now, depth, window));
                continue;
            };
            if redraw == Some(index) {
                left = left.saturating_sub(1);
                let depth = Ring::depth_centre_for(camera, now);
                let window = ring.window_for(camera, now);
                plan.draws.push(ring.start_over(index, now, depth, window));
                continue;
            }
            let wanted = ring.window_for(camera, axes);
            if wanted == ring.window {
                continue;
            }
            let overlaps = (wanted[0] - ring.window[0]).abs() < RING_TILES
                && (wanted[1] - ring.window[1]).abs() < RING_TILES;
            if !overlaps {
                // Nothing of it is of use where the camera now is.
                plan.draws
                    .push(ring.start_over(index, axes, ring.depth_centre, wanted));
                continue;
            }
            let before = ring.window;
            ring.window = wanted;
            let missing = ring.missing();
            let rects = ring.rectangles(missing);
            if rects.len() > left {
                // Stays where it is, still whole, until it can move in one frame.
                ring.window = before;
                continue;
            }
            left -= rects.len();
            for rect in rects {
                let draw = ring.draw_of(index, rect);
                plan.draws.push(draw);
            }
            ring.settle_keys(missing);
            ring.full = true;
        }
        if refresh {
            let count = (RING_TILES * RING_TILES) as usize;
            let rings = self.rings.len();
            let (ring, slot) = (self.refresh_next / count % rings, self.refresh_next % count);
            self.refresh_next = (self.refresh_next + 1) % (count * rings);
            if self.rings[ring].ready() {
                self.rings[ring].stale |= 1 << slot;
            }
        }
        // What changed in the world, as the budget allows.
        for (index, ring) in self.rings.iter_mut().enumerate() {
            if ring.stale == 0 || left == 0 {
                continue;
            }
            let rects = ring.rectangles(ring.stale);
            for rect in rects.into_iter().take(left) {
                left -= 1;
                let draw = ring.draw_of(index, rect);
                plan.draws.push(draw);
                let mut mask = 0u64;
                for y in rect.y..rect.y + rect.h {
                    for x in rect.x..rect.x + rect.w {
                        mask |= 1 << (y * RING_TILES as u32 + x);
                        ring.pending |= ring.composed_bit(i64::from(x), i64::from(y));
                    }
                }
                ring.stale &= !mask;
            }
        }
        for (index, ring) in self.rings.iter_mut().enumerate() {
            ring.mover_pending |= ring.movers_cover(moved);
            let due = frame.is_multiple_of(MOVER_PERIOD[index]);
            let whole = ring.full || !ring.composed;
            let mut tiles = ring.pending;
            if due {
                tiles |= ring.mover_pending;
            }
            if whole {
                tiles = u64::MAX;
            }
            if tiles == 0 {
                continue;
            }
            // Laying a tile lifts the movers off it: a ring laid at all has them drawn again.
            plan.compose[index] = tiles;
            plan.movers[index] = movers != RingMovers::None;
            if due || whole {
                ring.mover_pending = 0;
            }
            ring.pending = 0;
            ring.full = false;
            ring.composed = true;
        }
        plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVER: [(DVec3, f64); 1] = [(DVec3::ZERO, 0.5)];

    fn sun() -> DVec3 {
        DVec3::new(0.3, 0.8, 0.5)
    }

    fn across(axes: SunAxes, tiles: f64, ring: &Ring) -> DVec3 {
        axes.right * tiles * ring.tile_metres()
    }

    #[test]
    fn the_first_frame_draws_each_ring_whole() {
        let mut c = RingCache::new();
        let plan = c.plan(DVec3::ZERO, sun(), 2, RingMovers::None, &[], 0, false);
        assert_eq!(plan.draws.len(), RING_COUNT);
        for d in &plan.draws {
            assert_eq!(
                d.rect,
                SlotRect {
                    x: 0,
                    y: 0,
                    w: 8,
                    h: 8
                }
            );
        }
        assert_eq!(plan.compose, [u64::MAX; RING_COUNT]);
    }

    #[test]
    fn a_camera_standing_still_draws_nothing() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 0, false);
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 1, false);
        assert!(plan.draws.is_empty());
        assert_eq!(plan.compose, [0; RING_COUNT]);
    }

    #[test]
    fn a_tile_along_draws_one_column_of_the_finest_ring() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 0, false);
        let axes = c.ring(0).axes().unwrap();
        let step = across(axes, 1.0, c.ring(0));
        let plan = c.plan(step, sun(), 8, RingMovers::None, &[], 1, false);
        assert_eq!(plan.draws.len(), 1);
        let d = plan.draws[0];
        assert_eq!(d.ring, 0);
        assert_eq!((d.rect.w, d.rect.h), (1, 8));
        // The column leaving is the one the new tiles take.
        assert_eq!(d.rect.x, 0);
    }

    #[test]
    fn where_a_ring_stands_depends_only_on_where_the_camera_is() {
        // Two paths to one place: the same window, tile for tile.
        let (mut a, mut b) = (RingCache::new(), RingCache::new());
        a.plan(DVec3::ZERO, sun(), 64, RingMovers::None, &[], 0, false);
        b.plan(DVec3::ZERO, sun(), 64, RingMovers::None, &[], 0, false);
        let axes = a.ring(0).axes().unwrap();
        let end = across(axes, 3.25, a.ring(0));
        a.plan(end, sun(), 64, RingMovers::None, &[], 1, false);
        for k in 1..=13 {
            b.plan(
                end * f64::from(k) / 13.0,
                sun(),
                64,
                RingMovers::None,
                &[],
                k as u64,
                false,
            );
        }
        for i in 0..RING_COUNT {
            assert_eq!(a.ring(i).window, b.ring(i).window);
        }
    }

    #[test]
    fn every_tile_in_a_window_is_held_after_a_walk() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 64, RingMovers::None, &[], 0, false);
        let axes = c.ring(0).axes().unwrap();
        for k in 1..300 {
            let at = axes.right * f64::from(k) * 0.37 + axes.up * f64::from(k) * 0.21;
            c.plan(at, sun(), 64, RingMovers::None, &[], k as u64, false);
            assert_eq!(c.ring(0).missing(), 0, "after step {k}");
            assert_eq!(c.ring(4).missing(), 0, "after step {k}");
        }
    }

    #[test]
    fn a_rectangle_never_runs_across_the_seam() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 64, RingMovers::None, &[], 0, false);
        let axes = c.ring(0).axes().unwrap();
        let t = c.ring(0).tile_metres();
        c.plan(
            axes.right * 3.0 * t + axes.up * 2.0 * t,
            sun(),
            64,
            RingMovers::None,
            &[],
            1,
            false,
        );
        // All the slots: four rectangles at most, none crossing where the world tiles jump.
        let r = c.ring(0).rectangles(u64::MAX);
        assert_eq!(r.len(), 4);
        for rect in r {
            for s in 1..rect.w {
                assert_eq!(
                    c.ring(0).slot_tile(0, i64::from(rect.x + s)),
                    c.ring(0).slot_tile(0, i64::from(rect.x)) + i64::from(s)
                );
            }
        }
    }

    #[test]
    fn the_copies_cover_the_composed_layer_once() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 64, RingMovers::None, &[], 0, false);
        let axes = c.ring(0).axes().unwrap();
        let t = c.ring(0).tile_metres();
        c.plan(
            axes.right * 5.5 * t + axes.up * 3.5 * t,
            sun(),
            64,
            RingMovers::None,
            &[],
            1,
            false,
        );
        let copies = c.ring(0).compose_copies(u64::MAX);
        assert_eq!(copies.len(), 4);
        let area: u32 = copies.iter().map(|c| c.size[0] * c.size[1]).sum();
        assert_eq!(area, RING_TEXELS * RING_TEXELS);
        // The window's first tile lands in the corner.
        let corner = copies.iter().find(|c| c.to == [0, 0]).unwrap();
        assert_eq!(
            corner.from,
            [5 * TILE_TEXELS, 3 * TILE_TEXELS],
            "the wrap's offset"
        );
    }

    #[test]
    fn a_tight_budget_holds_a_ring_back_whole() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 64, RingMovers::None, &[], 0, false);
        let axes = c.ring(0).axes().unwrap();
        let before = c.ring(0).window;
        let plan = c.plan(
            across(axes, 1.0, c.ring(0)),
            sun(),
            0,
            RingMovers::None,
            &[],
            1,
            false,
        );
        assert!(plan.draws.is_empty());
        assert_eq!(c.ring(0).window, before);
        assert_eq!(c.ring(0).missing(), 0);
    }

    #[test]
    fn a_far_jump_draws_the_ring_again_whatever_the_budget() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 0, false);
        let axes = c.ring(0).axes().unwrap();
        let plan = c.plan(
            axes.right * 500.0,
            sun(),
            0,
            RingMovers::None,
            &[],
            1,
            false,
        );
        assert!(plan.draws.iter().any(|d| d.ring == 0 && d.rect.w == 8));
        assert_eq!(c.ring(0).missing(), 0);
    }

    #[test]
    fn a_sun_that_turned_redraws_one_ring_a_frame() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 0, false);
        let turned = DVec3::new(0.4, 0.8, 0.45);
        let plan = c.plan(DVec3::ZERO, turned, 8, RingMovers::None, &[], 1, false);
        assert_eq!(plan.draws.len(), 1);
        assert_eq!(plan.draws[0].ring, 0);
        let plan = c.plan(DVec3::ZERO, turned, 8, RingMovers::None, &[], 2, false);
        assert_eq!(plan.draws[0].ring, 1);
        for f in 3..6 {
            assert_eq!(
                c.plan(DVec3::ZERO, turned, 8, RingMovers::None, &[], f, false)
                    .draws
                    .len(),
                1
            );
        }
        assert!(
            c.plan(DVec3::ZERO, turned, 8, RingMovers::None, &[], 6, false)
                .draws
                .is_empty()
        );
    }

    #[test]
    fn a_sun_that_keeps_turning_serves_every_ring() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 0, false);
        let mut served = [0_u32; RING_COUNT];
        for f in 1..=120_u32 {
            let t = f as f64 * 0.01;
            let turned = DVec3::new(t.sin(), 0.8, t.cos());
            for d in c
                .plan(
                    DVec3::ZERO,
                    turned,
                    8,
                    RingMovers::None,
                    &[],
                    u64::from(f),
                    false,
                )
                .draws
            {
                served[d.ring] += 1;
            }
        }
        assert!(served.iter().all(|n| *n >= 2), "{served:?}");
    }

    #[test]
    fn asked_to_refresh_it_goes_round_every_tile() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 0, false);
        let mut drawn = 0;
        for f in 1..=(64 * RING_COUNT as u64) {
            drawn += c
                .plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], f, true)
                .draws
                .len();
        }
        assert_eq!(drawn, 64 * RING_COUNT);
    }

    #[test]
    fn a_huge_change_costs_only_the_window() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 0, false);
        c.mark_changed(DVec3::new(1e7, 0.0, 0.0), 2e6);
        c.mark_changed(DVec3::ZERO, 1e7);
        assert_eq!(c.ring(0).stale, u64::MAX);
    }

    #[test]
    fn a_sun_barely_moved_redraws_nothing() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 0, false);
        let barely = sun().normalize() + DVec3::new(1e-5, 0.0, 0.0);
        assert!(
            c.plan(DVec3::ZERO, barely, 8, RingMovers::None, &[], 1, false)
                .draws
                .is_empty()
        );
    }

    #[test]
    fn what_changed_is_drawn_again_under_its_footprint() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 0, false);
        c.mark_changed(DVec3::ZERO, 0.1);
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 1, false);
        // One small rectangle in each ring, near rings first.
        let rings: Vec<_> = plan.draws.iter().map(|d| d.ring).collect();
        assert_eq!(rings, vec![0, 1, 2, 3, 4]);
        for d in &plan.draws {
            assert!(d.rect.w <= 2 && d.rect.h <= 2);
        }
        assert!(
            c.plan(DVec3::ZERO, sun(), 8, RingMovers::None, &[], 2, false)
                .draws
                .is_empty()
        );
    }

    #[test]
    fn the_movers_of_far_rings_come_less_often() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &MOVER, 0, false);
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &MOVER, 1, false);
        assert_eq!(plan.movers, [true, false, false, false, false]);
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &MOVER, 2, false);
        assert_eq!(plan.movers, [true, true, true, false, false]);
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &MOVER, 8, false);
        assert_eq!(plan.movers, [true; RING_COUNT]);
    }

    #[test]
    fn only_the_tiles_a_mover_touches_are_laid_again() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &MOVER, 0, false);
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &MOVER, 1, false);
        // Round the camera: the middle of the window, a few tiles of the 64.
        assert!(plan.compose[0] != 0 && plan.compose[0].count_ones() <= 4);
        let copies = c.ring(0).compose_copies(plan.compose[0]);
        assert_eq!(copies.len() as u32, plan.compose[0].count_ones());
        for copy in copies {
            assert_eq!(copy.size, [TILE_TEXELS, TILE_TEXELS]);
        }
    }

    #[test]
    fn a_ring_far_movers_skip_keeps_what_they_touched_for_its_turn() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &[], 0, false);
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &MOVER, 1, false);
        assert_eq!(plan.compose[1], 0, "not its frame");
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &[], 2, false);
        assert_ne!(plan.compose[1], 0, "its frame: what moved last frame too");
    }

    #[test]
    fn nothing_moved_lays_nothing() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::Moving, &[], 0, false);
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::Standing, &[], 1, false);
        assert_eq!(plan.compose, [0; RING_COUNT]);
        assert_eq!(plan.movers, [false; RING_COUNT]);
    }

    #[test]
    fn a_static_tile_drawn_again_has_the_movers_drawn_over_it() {
        let mut c = RingCache::new();
        c.plan(DVec3::ZERO, sun(), 8, RingMovers::Standing, &[], 0, false);
        c.mark_changed(DVec3::ZERO, 0.1);
        let plan = c.plan(DVec3::ZERO, sun(), 8, RingMovers::Standing, &[], 1, false);
        assert_ne!(plan.compose[0], 0);
        assert!(plan.movers[0]);
    }

    #[test]
    fn the_bounds_of_tiles() {
        assert_eq!(Ring::tiles_bounds(u64::MAX), [0, 0, 8, 8]);
        assert_eq!(Ring::tiles_bounds(1 << 9), [1, 1, 1, 1]);
        assert_eq!(Ring::tiles_bounds((1 << 9) | (1 << 27)), [1, 1, 3, 3]);
    }

    #[test]
    fn a_point_lands_where_the_matrix_says_it_does() {
        let mut c = RingCache::new();
        c.plan(
            DVec3::new(100.0, 5.0, -40.0),
            sun(),
            8,
            RingMovers::None,
            &[],
            0,
            false,
        );
        let camera = DVec3::new(100.0, 5.0, -40.0);
        let ring = c.ring(1);
        let axes = ring.axes().unwrap();
        let t = ring.tile_metres();
        // The window's first corner, a little above the camera's height along the sun.
        let corner = axes.right * ring.window[0] as f64 * t
            + axes.up * ring.window[1] as f64 * t
            + axes.sun * camera.dot(axes.sun);
        let m = ring.clip_from_relative(camera, ring.window, [8, 8]);
        let clip = m.project_point3((corner - camera).as_vec3());
        assert!((clip.x + 1.0).abs() < 1e-3 && (clip.y + 1.0).abs() < 1e-3);
        assert!(clip.z > 0.0 && clip.z < 1.0);
        // And in the sampling's terms: the corner is (0, 0).
        let s = ring.sampling(camera, 7);
        let rel = (corner - camera).as_vec3();
        let u = (glam::Vec3::from_slice(&s.axis_u).dot(rel) + s.axis_u[3]) * s.inv_width;
        let v = (glam::Vec3::from_slice(&s.axis_v).dot(rel) + s.axis_v[3]) * s.inv_width;
        assert!(u.abs() < 1e-3 && v.abs() < 1e-3);
    }

    #[test]
    fn the_slots_round_a_tile_are_its_own_and_its_neighbours_in_the_window() {
        let camera = DVec3::new(10.0, 2.0, 3.0);
        let mut c = RingCache::new();
        c.plan(camera, sun(), 8, RingMovers::None, &[], 0, false);
        let ring = c.ring(0);
        let window = ring.window();
        // A tile in the middle of the window: its own slot, and with one more all round, nine.
        let tile = [window[0] + 3, window[1] + 4];
        let [a, b] = ring.tiles_corners(tile, [1, 1]).unwrap();
        assert_eq!(ring.slots_round(a, b, 0), vec![[3, 4]]);
        let round = ring.slots_round(a, b, 1);
        assert_eq!(round.len(), 9);
        for v in 3..=5 {
            for u in 2..=4 {
                assert!(round.contains(&[u, v]), "{u}, {v}");
            }
        }
        // At the window's first corner the neighbours past the window are left out: four.
        let [a, b] = ring.tiles_corners(window, [1, 1]).unwrap();
        let corner = ring.slots_round(a, b, 1);
        assert_eq!(corner.len(), 4);
        assert!(corner.contains(&[0, 0]) && corner.contains(&[1, 1]));
        // A slot is the tile's place in the image wherever the window has gone since: after the
        // camera moves a tile along, the same tile keeps its slot.
        let before = ring.slots_round(
            ring.tiles_corners(tile, [1, 1]).unwrap()[0],
            ring.tiles_corners(tile, [1, 1]).unwrap()[1],
            0,
        );
        let axes = ring.axes().unwrap();
        let moved = camera + axes.right * ring.tile_metres();
        c.plan(moved, sun(), 8, RingMovers::None, &[], 1, false);
        let ring = c.ring(0);
        let [a, b] = ring.tiles_corners(tile, [1, 1]).unwrap();
        assert_eq!(ring.slots_round(a, b, 0), before);
        // Nothing before the ring is drawn.
        assert!(RingCache::new().ring(0).slots_round(a, b, 1).is_empty());
    }

    #[test]
    fn the_planes_hold_the_rectangle() {
        let camera = DVec3::new(10.0, 2.0, 3.0);
        let mut c = RingCache::new();
        c.plan(camera, sun(), 8, RingMovers::None, &[], 0, false);
        let ring = c.ring(0);
        let axes = ring.axes().unwrap();
        let p = ring.planes(camera, ring.window, [8, 8]);
        let t = ring.tile_metres();
        let middle = axes.right * (ring.window[0] as f64 + 4.0) * t
            + axes.up * (ring.window[1] as f64 + 4.0) * t;
        let rel = (middle - camera).as_vec3();
        // Any height along the sun.
        for height in [-3000.0, 0.0, 3000.0_f32] {
            let at = rel + axes.sun.as_vec3() * height;
            for plane in p {
                assert!(glam::Vec3::from_slice(&plane).dot(at) + plane[3] >= 0.0);
            }
        }
        let outside = rel + axes.right.as_vec3() * (5.0 * t as f32);
        assert!(
            p.iter()
                .any(|plane| glam::Vec3::from_slice(plane).dot(outside) + plane[3] < 0.0)
        );
    }

    #[test]
    fn the_heights_are_two_levels_whose_axes_are_the_worlds() {
        let mut c = RingCache::heights();
        assert_eq!(c.count(), HEIGHT_LEVELS);
        let camera = DVec3::new(130.0, 40.0, -75.0);
        let plan = c.plan(camera, DVec3::Y, 2, RingMovers::None, &[], 0, false);
        assert_eq!(plan.draws.len(), HEIGHT_LEVELS);
        let axes = c.ring(0).axes().unwrap();
        assert_eq!(
            (axes.right, axes.up, axes.sun),
            (DVec3::Z, DVec3::X, DVec3::Y)
        );
        assert_eq!(c.ring(0).texel(), 0.25);
        assert_eq!(c.ring(1).texel(), 1.0);
        // A sun that never turns: nothing more to draw while the camera stands.
        let plan = c.plan(camera, DVec3::Y, 2, RingMovers::None, &[], 1, false);
        assert!(plan.draws.is_empty());
        // Asked to refresh, it goes round its own tiles and no ring it does not have.
        for f in 2..200 {
            c.plan(camera, DVec3::Y, 2, RingMovers::None, &[], f, true);
        }
        c.clear();
        assert_eq!(c.count(), HEIGHT_LEVELS);
        assert!(!c.ring(0).ready());
        assert_eq!(c.ring(1).width(), HEIGHT_WIDTHS[1]);
    }

    #[test]
    fn the_crowns_are_one_level_read_as_the_heights_fine_one() {
        let mut crowns = RingCache::crowns();
        assert_eq!(crowns.count(), 1);
        let camera = DVec3::new(130.0, 40.0, -75.0);
        let plan = crowns.plan(camera, DVec3::Y, 2, RingMovers::None, &[], 0, false);
        assert_eq!(plan.draws.len(), 1);
        // The same texels over the same ground as the heights' fine level: a march reads a
        // crown's top and the ground's under it in one column.
        let mut heights = RingCache::heights();
        heights.plan(camera, DVec3::Y, 2, RingMovers::None, &[], 0, false);
        let (c, h) = (
            crowns.ring(0).heights(camera, 7),
            heights.ring(0).heights(camera, 7),
        );
        assert_eq!(
            (c.window, c.wrap, c.bottom, c.texel, c.width),
            (h.window, h.wrap, h.bottom, h.texel, h.width)
        );
        // Nothing more to draw while the camera stands, and a refresh goes round its one level.
        let plan = crowns.plan(camera, DVec3::Y, 2, RingMovers::None, &[], 1, false);
        assert!(plan.draws.is_empty());
        for f in 2..200 {
            crowns.plan(camera, DVec3::Y, 2, RingMovers::None, &[], f, true);
        }
        // The undersides: the same level seen from below, over the same ground. Its axes across
        // run along -z and x where the tops' run along z and x (`underside_in`).
        let mut undersides = RingCache::crowns();
        let plan = undersides.plan(camera, DVec3::NEG_Y, 2, RingMovers::None, &[], 0, false);
        assert_eq!(plan.draws.len(), 1);
        let u = undersides.ring(0).heights(camera, 8);
        assert_eq!((u.texel, u.width), (c.texel, c.width));
        let axes = undersides.ring(0).axes().expect("planned");
        assert!(axes.right.abs_diff_eq(DVec3::NEG_Z, 1e-12));
        assert!(axes.up.abs_diff_eq(DVec3::X, 1e-12));
        // The ground a draw covers is the same seen from above and from below: what closes the
        // crowns (D-123) goes by it.
        let draw = &plan.draws[0];
        let [a, b] = undersides
            .ring(0)
            .tiles_corners(draw.tile, [draw.rect.w, draw.rect.h])
            .expect("planned");
        let t = undersides.ring(0).tile_metres();
        assert_eq!(a.y, 0.0);
        assert!((a.x - draw.tile[1] as f64 * t).abs() < 1e-9);
        assert!((a.z + draw.tile[0] as f64 * t).abs() < 1e-9);
        assert!((b.x - a.x - f64::from(draw.rect.h) * t).abs() < 1e-9);
        assert!((a.z - b.z - f64::from(draw.rect.w) * t).abs() < 1e-9);
        let mut tops = RingCache::crowns();
        let plan = tops.plan(camera, DVec3::Y, 2, RingMovers::None, &[], 0, false);
        let draw = &plan.draws[0];
        let [a, b] = tops
            .ring(0)
            .tiles_corners(draw.tile, [draw.rect.w, draw.rect.h])
            .expect("planned");
        assert!((a.z - draw.tile[0] as f64 * t).abs() < 1e-9);
        assert!((b.z - a.z - f64::from(draw.rect.w) * t).abs() < 1e-9);
        assert!((b.x - a.x - f64::from(draw.rect.h) * t).abs() < 1e-9);
        // The camera stands in both windows.
        for ring in [undersides.ring(0), tops.ring(0)] {
            let [w0, w1] = ring
                .tiles_corners(ring.window(), [RING_TILES as u32; 2])
                .expect("planned");
            assert!(camera.x > w0.x.min(w1.x) && camera.x < w0.x.max(w1.x));
            assert!(camera.z > w0.z.min(w1.z) && camera.z < w0.z.max(w1.z));
        }
        // The record the marches read, as `HeightSet` in `heights.slang`.
        assert_eq!(std::mem::size_of::<GpuHeightSet>(), 176);
        assert_eq!(std::mem::offset_of!(GpuHeightSet, pyramids), 168);
        assert_eq!(std::mem::offset_of!(GpuHeightSet, closed_density), 160);
        assert_eq!(std::mem::offset_of!(GpuHeightSet, closed), 144);
        assert_eq!(std::mem::offset_of!(GpuHeightSet, tops), 152);
        assert_eq!(HEIGHT_TOPS_FLOATS, 193);
    }

    #[test]
    fn a_height_is_read_where_its_tile_was_drawn() {
        // After a walk the window no longer starts at the image's corner: a point's place in the
        // wrapped image is its world tile's slot, which the draws' rectangles used.
        let mut c = RingCache::heights();
        c.plan(DVec3::ZERO, DVec3::Y, 64, RingMovers::None, &[], 0, false);
        let camera = DVec3::new(-70.0, 3.0, 200.0);
        c.plan(camera, DVec3::Y, 64, RingMovers::None, &[], 1, false);
        let ring = c.ring(0);
        assert_eq!(ring.missing(), 0);
        let t = ring.tile_metres();
        let level = ring.heights(camera, 5);
        for point in [DVec3::new(-60.0, 0.0, 190.0), DVec3::new(100.0, 9.0, 60.0)] {
            let rel = (point - camera).as_vec3();
            let across = [rel.z + level.window[0], rel.x + level.window[1]];
            for (axis, world) in [point.z, point.x].into_iter().enumerate() {
                assert!(across[axis] >= 0.0 && across[axis] < level.width);
                let slot = ((world / t).floor() as i64 - ring.base[axis]).rem_euclid(RING_TILES);
                let wrapped = (across[axis] + level.wrap[axis]).rem_euclid(level.width);
                assert_eq!((f64::from(wrapped) / t).floor() as i64, slot);
                // And within the tile, where the draw's matrix puts it.
                let within = f64::from(wrapped) - slot as f64 * t;
                assert!((within - world.rem_euclid(t)).abs() < 1e-3);
            }
            // Its height over the bottom of the range, as the draw's depth holds it.
            let m = ring.clip_from_relative(camera, ring.window, [8, 8]);
            let depth = m.project_point3(rel).z;
            let over = rel.y + level.bottom;
            assert!((depth * (2.0 * DEPTH_HALF_RANGE) as f32 - over).abs() < 1e-2);
        }
    }

    #[test]
    fn nothing_samples_a_ring_not_composed() {
        let c = RingCache::new();
        assert_eq!(c.ring(0).sampling(DVec3::ZERO, 3).image, u32::MAX);
    }
}
