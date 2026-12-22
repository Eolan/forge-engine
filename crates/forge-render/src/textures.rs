//! Procedural surface textures (issue #20): tileable albedo and normal maps generated from a
//! seed at start-up, with their mip chains, for the material table's triplanar projection.
//!
//! Every texture is square, a power of two and periodic: the noise lattices wrap at the
//! texture's edge, so a repeat shows no seam. Albedo is stored in sRGB (its mips are averaged
//! in linear light), normals in tangent space as `xyz * 0.5 + 0.5` (their mips average the
//! vectors and renormalise them).

use std::fmt::Debug;
use std::io;
use std::sync::OnceLock;

use forge_core::derived::{DerivedCache, KeyHasher, Sink, Source, Stored};
use forge_core::hash::{hash_cell2, unit_f32};
use forge_core::pack::par_chunks_mut;

/// Where a program keeps the generated textures between its starts ([`keep_in`]).
static KEPT: OnceLock<DerivedCache> = OnceLock::new();

/// Keeps the generated textures in `cache` from now on, each under its generator, its inputs and
/// a digest of the code that makes it: the next start reads them back instead of making them
/// again (#274: 0.4 s of the village's 1.6). Only the first call counts; without one (the
/// tests), every texture is made.
pub fn keep_in(cache: DerivedCache) {
    let _ = KEPT.set(cache);
}

/// `make`'s product made by other code than this file's (`code`, a digest of its source): from
/// the cache [`keep_in`] set when it is in it, else made and stored (the smoke's flipbook,
/// [`crate::smoke_bake::flipbook`]).
pub(crate) fn kept_by<T: Stored>(
    product: &str,
    inputs: &impl Debug,
    code: u64,
    make: impl FnOnce() -> T,
) -> T {
    let Some(cache) = KEPT.get() else {
        return make();
    };
    cache
        .get_or_make(product, KeyHasher::new().debug(inputs).key(code), make)
        .value
}

/// `make`'s textures, from the cache [`keep_in`] set when they are in it, else made and stored.
fn kept<T: Stored>(product: &str, inputs: &impl Debug, make: impl FnOnce() -> T) -> T {
    let Some(cache) = KEPT.get() else {
        return make();
    };
    // This file and the hashes it draws its noise from, their line endings left out.
    static CODE: OnceLock<u64> = OnceLock::new();
    let code = *CODE.get_or_init(|| {
        [
            include_str!("textures.rs"),
            include_str!("../../forge-core/src/hash.rs"),
        ]
        .iter()
        .flat_map(|text| text.bytes())
        .filter(|&b| b != b'\r')
        .fold(0xcbf2_9ce4_8422_2325, |h: u64, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    });
    cache
        .get_or_make(product, KeyHasher::new().debug(inputs).key(code), make)
        .value
}

impl Stored for TextureData {
    fn put(&self, sink: &mut Sink<'_>) -> io::Result<()> {
        self.name.to_string().put(sink)?;
        self.size.put(sink)?;
        self.height.put(sink)?;
        self.srgb.put(sink)?;
        self.levels.put(sink)
    }

    fn take(source: &mut Source<'_>) -> io::Result<Self> {
        Ok(Self {
            name: String::take(source)?.into(),
            size: u32::take(source)?,
            height: u32::take(source)?,
            srgb: bool::take(source)?,
            levels: Vec::take(source)?,
        })
    }
}

/// A texture's pixels: RGBA8 level after level, level 0 first, down to 1 × 1.
#[derive(Clone, Debug)]
pub struct TextureData {
    /// A name for the debugger and the logs.
    pub name: std::borrow::Cow<'static, str>,
    /// Level 0's width in pixels.
    pub size: u32,
    /// Level 0's height in pixels (`size` but for a model's images, #166).
    pub height: u32,
    /// sRGB-encoded colour (albedo), else linear data (normals).
    pub srgb: bool,
    /// Every level's RGBA8 pixels, rows top to bottom.
    pub levels: Vec<Vec<u8>>,
}

/// Value noise that repeats every `period` lattice cells, at `(x, y)` in cells.
fn periodic_noise(seed: u64, x: f32, y: f32, period: u32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    // Quintic fade: continuous second derivative, so the normals derived from it are smooth.
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (sx, sy) = (fade(tx), fade(ty));
    let p = period as i32;
    let lattice = |i: i32, j: i32| {
        unit_f32(hash_cell2(
            seed,
            (fx as i32 + i).rem_euclid(p),
            (fy as i32 + j).rem_euclid(p),
        ))
    };
    let top = lattice(0, 0) + (lattice(1, 0) - lattice(0, 0)) * sx;
    let bottom = lattice(0, 1) + (lattice(1, 1) - lattice(0, 1)) * sx;
    top + (bottom - top) * sy
}

/// Fractal sum of `octaves` of periodic noise at texture coordinates `(u, v)` in [0, 1): the
/// first octave has `period` cells across the texture, each next one twice as many.
fn fbm(seed: u64, u: f32, v: f32, period: u32, octaves: u32) -> f32 {
    let (mut sum, mut norm, mut amplitude) = (0.0, 0.0, 0.5);
    for octave in 0..octaves {
        let cells = period << octave;
        let s = seed.wrapping_add(u64::from(octave) * 0x9E37_79B9);
        sum += amplitude * periodic_noise(s, u * cells as f32, v * cells as f32, cells);
        norm += amplitude;
        amplitude *= 0.5;
    }
    sum / norm
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn to_byte(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// The fewest rows of a generated level a thread takes (a thread costs tens of microseconds to
/// start).
const ROWS_PER_THREAD: usize = 16;
/// Texels a chunk of [`encode`]'s parallel work.
const ENCODE_CHUNK: usize = 1 << 15;

/// `f(x, y)` for every texel of a level `width` texels wide and `count` texels in all, the rows
/// spread over the threads: each texel's value depends on it alone, never on the threads (the
/// generated textures took 1.4 s of one thread at the village's start).
fn texels<T: Send + Default + Clone>(
    width: usize,
    count: usize,
    f: impl Fn(usize, usize) -> T + Sync,
) -> Vec<T> {
    let mut out = vec![T::default(); count];
    par_chunks_mut(&mut out, width.max(1), ROWS_PER_THREAD, |y, row| {
        for (x, texel) in row.iter_mut().enumerate() {
            *texel = f(x, y);
        }
    });
    out
}

/// A level's RGBA8 bytes, `f` encoding each texel, in chunks the threads share.
fn encode<T: Sync>(level: &[T], f: impl Fn(&T) -> [u8; 4] + Sync) -> Vec<u8> {
    let mut out = vec![0u8; level.len() * 4];
    par_chunks_mut(&mut out, 4 * ENCODE_CHUNK, 1, |i, chunk| {
        for (k, texel) in chunk.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *texel = f(&level[i * ENCODE_CHUNK + k]);
        }
    });
    out
}

/// Samples `f(u, v)` at every texel centre of a `size × size` grid.
fn grid<T: Send + Default + Clone>(size: u32, f: impl Fn(f32, f32) -> T + Sync) -> Vec<T> {
    texels(size as usize, (size * size) as usize, |x, y| {
        f(
            (x as f32 + 0.5) / size as f32,
            (y as f32 + 0.5) / size as f32,
        )
    })
}

/// An albedo texture from linear colours, with its mips averaged in linear light.
fn albedo_texture(name: &'static str, size: u32, linear: Vec<[f32; 3]>) -> TextureData {
    let encode = |level: &[[f32; 3]]| {
        encode(level, |c| {
            [
                to_byte(linear_to_srgb(c[0])),
                to_byte(linear_to_srgb(c[1])),
                to_byte(linear_to_srgb(c[2])),
                255,
            ]
        })
    };
    let mut levels = vec![encode(&linear)];
    let (mut current, mut side) = (linear, size);
    while side > 1 {
        let half = side / 2;
        current = downsample(&current, side, |a, b, c, d| {
            [0, 1, 2].map(|k| (a[k] + b[k] + c[k] + d[k]) * 0.25)
        });
        side = half;
        levels.push(encode(&current));
    }
    TextureData {
        name: name.into(),
        size,
        height: size,
        srgb: true,
        levels,
    }
}

/// A tangent-space normal map from a periodic height field (`heights`, in texels of height
/// per texel of distance times `strength`).
fn normal_texture(name: &'static str, size: u32, heights: &[f32], strength: f32) -> TextureData {
    let at = |x: i64, y: i64| {
        let s = i64::from(size);
        heights[(y.rem_euclid(s) * s + x.rem_euclid(s)) as usize]
    };
    let normals = texels(size as usize, heights.len(), |x, y| {
        let (x, y) = (x as i64, y as i64);
        // Tangent x runs along +u and y along +v (down the rows), the axes the triplanar
        // projection maps to object space.
        let dx = (at(x + 1, y) - at(x - 1, y)) * 0.5 * strength;
        let dy = (at(x, y + 1) - at(x, y - 1)) * 0.5 * strength;
        normalize([-dx, -dy, 1.0])
    });
    let encode = |level: &[[f32; 3]]| {
        encode(level, |n| {
            [
                to_byte(n[0] * 0.5 + 0.5),
                to_byte(n[1] * 0.5 + 0.5),
                to_byte(n[2] * 0.5 + 0.5),
                255,
            ]
        })
    };
    let mut levels = vec![encode(&normals)];
    let (mut current, mut side) = (normals, size);
    while side > 1 {
        current = downsample(&current, side, |a, b, c, d| {
            normalize([0, 1, 2].map(|k| a[k] + b[k] + c[k] + d[k]))
        });
        side /= 2;
        levels.push(encode(&current));
    }
    TextureData {
        name: name.into(),
        size,
        height: size,
        srgb: false,
        levels,
    }
}

/// A height map (D-107) from a periodic height field: its value over the field's range in red,
/// the lowest 0 and the highest 1, its levels box-filtered.
fn height_map(name: &'static str, size: u32, heights: &[f32]) -> TextureData {
    let (low, high) = heights
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    let span = (high - low).max(1e-6);
    let unit: Vec<f32> = heights.iter().map(|&v| (v - low) / span).collect();
    let bytes = |level: &[f32]| {
        encode(level, |&v| {
            let b = to_byte(v);
            [b, b, b, 255]
        })
    };
    let mut levels = vec![bytes(&unit)];
    let (mut current, mut side) = (unit, size);
    while side > 1 {
        current = downsample(&current, side, |a, b, c, d| (a + b + c + d) * 0.25);
        side /= 2;
        levels.push(bytes(&current));
    }
    TextureData {
        name: name.into(),
        size,
        height: size,
        srgb: false,
        levels,
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length > 0.0 {
        v.map(|c| c / length)
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Halves a `side × side` level, each texel from its 2 × 2 block.
fn downsample<T: Copy + Send + Sync + Default>(
    level: &[T],
    side: u32,
    f: impl Fn(T, T, T, T) -> T + Sync,
) -> Vec<T> {
    let half = side / 2;
    let s = side as usize;
    texels(half as usize, (half * half) as usize, |x, y| {
        let i = 2 * y * s + 2 * x;
        f(level[i], level[i + 1], level[i + s], level[i + s + 1])
    })
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The relief [`rock`]'s normal map is made from.
fn rock_heights(seed: u64, size: u32) -> Vec<f32> {
    grid(size, |u, v| {
        let base = fbm(seed, u, v, 4, 6);
        let fine = fbm(seed ^ 0xF1E, u, v, 32, 3);
        base * 0.8 + fine * 0.2
    })
}

/// [`rock`]'s height map (D-107).
pub fn rock_height(seed: u64, size: u32) -> TextureData {
    height_map("rock height", size, &rock_heights(seed, size))
}

/// Bare rock: mottled grey with dark crevices; the relief of weathered stone.
pub fn rock(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-rock", &(seed, size), || {
        let heights = rock_heights(seed, size);
        let colours = grid(size, |u, v| {
            let mottle = fbm(seed ^ 0xC01, u, v, 8, 5);
            let grain = fbm(seed ^ 0x6A1, u, v, 64, 2);
            let base = fbm(seed, u, v, 4, 6);
            let crevice = smoothstep(0.30, 0.55, base);
            let grey = 0.30 + 0.25 * mottle + 0.08 * (grain - 0.5);
            let c = grey * (0.55 + 0.45 * crevice);
            [c, c * 0.98, c * 0.95]
        });
        [
            albedo_texture("rock albedo", size, colours),
            normal_texture("rock normal", size, &heights, size as f32 / 24.0),
        ]
    })
}

/// The relief [`concrete`]'s normal map is made from.
fn concrete_heights(seed: u64, size: u32) -> Vec<f32> {
    grid(size, |u, v| {
        let pores = fbm(seed ^ 0x9E, u, v, 64, 2);
        let pits = smoothstep(0.72, 0.8, pores);
        0.5 * fbm(seed, u, v, 16, 3) - pits
    })
}

/// [`concrete`]'s height map (D-107).
pub fn concrete_height(seed: u64, size: u32) -> TextureData {
    height_map("concrete height", size, &concrete_heights(seed, size))
}

/// Cast concrete: light grey with stains, pores and faint formwork lines.
pub fn concrete(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-concrete", &(seed, size), || {
        let heights = concrete_heights(seed, size);
        let colours = grid(size, |u, v| {
            let stain = fbm(seed ^ 0x57A, u, v, 3, 5);
            let speck = fbm(seed ^ 0x5EC, u, v, 128, 1);
            // Formwork panels: a darker line every quarter of the texture.
            let line = (1.0
                - smoothstep(0.0, 0.004, (v * 4.0).fract().min(1.0 - (v * 4.0).fract())))
                * 0.12;
            let c = (0.42 + 0.18 * stain + 0.06 * (speck - 0.5)) * (1.0 - line);
            [c, c * 0.99, c * 0.97]
        });
        [
            albedo_texture("concrete albedo", size, colours),
            normal_texture("concrete normal", size, &heights, size as f32 / 256.0),
        ]
    })
}

/// [`brick`]'s mortar joints, of a brick's height.
const BRICK_MORTAR: f32 = 0.06;

/// Where (u, v) falls in [`brick`]'s bond, 8 across and 16 rows per repeat: its brick's cell and how
/// far inside the brick it is (0 at the mortar's centre line, 1 well inside).
fn brick_cell(u: f32, v: f32) -> (i32, i32, f32) {
    const ACROSS: f32 = 8.0;
    const ROWS: f32 = 16.0;
    let row = (v * ROWS).floor();
    let shift = if row as i32 % 2 == 0 { 0.0 } else { 0.5 };
    let x = u * ACROSS + shift;
    let col = x.floor().rem_euclid(ACROSS);
    let (fx, fy) = (x.fract(), (v * ROWS).fract());
    // Distance to the nearest joint in brick heights (a brick is twice as long as tall).
    let edge = (fx.min(1.0 - fx) * 2.0 * ROWS / ACROSS * 0.5).min(fy.min(1.0 - fy));
    (col as i32, row as i32, edge)
}

/// The relief [`brick`]'s normal map is made from.
fn brick_heights(seed: u64, size: u32) -> Vec<f32> {
    grid(size, |u, v| {
        let (_, _, edge) = brick_cell(u, v);
        let inset = smoothstep(BRICK_MORTAR * 0.5, BRICK_MORTAR, edge);
        inset * 0.8 + 0.2 * fbm(seed ^ 0xB1, u, v, 32, 3)
    })
}

/// [`brick`]'s height map (D-107).
pub fn brick_height(seed: u64, size: u32) -> TextureData {
    height_map("brick height", size, &brick_heights(seed, size))
}

/// Bricks in running bond, 8 across and 16 rows per repeat: fired clay in varied reds and
/// browns, recessed grey mortar.
pub fn brick(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-brick", &(seed, size), || {
        const MORTAR: f32 = BRICK_MORTAR;
        let cell = brick_cell;
        let heights = brick_heights(seed, size);
        let colours = grid(size, |u, v| {
            let (col, row, edge) = cell(u, v);
            let brick = unit_f32(hash_cell2(seed, col, row));
            let tone = unit_f32(hash_cell2(seed ^ 0x70E, col, row));
            let clay = mix3([0.30, 0.09, 0.05], [0.36, 0.17, 0.09], brick);
            let clay = mix3(clay, [0.20, 0.08, 0.05], tone * tone * 0.6);
            let grit = 0.85 + 0.3 * fbm(seed ^ 0x6217, u, v, 64, 2);
            let clay = clay.map(|c| c * grit);
            let mortar =
                [0.40, 0.38, 0.35].map(|c| c * (0.9 + 0.2 * fbm(seed ^ 0x3A, u, v, 32, 2)));
            mix3(mortar, clay, smoothstep(MORTAR * 0.5, MORTAR, edge))
        });
        [
            albedo_texture("brick albedo", size, colours),
            normal_texture("brick normal", size, &heights, size as f32 / 64.0),
        ]
    })
}

/// Stone paving: pale limestone slabs in running bond, 4 across and 6 rows per repeat, each
/// slab its own tint and wear, in fine dark joints; for pavements, lanes and squares.
pub fn paving(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-paving", &(seed, size), || {
        const ACROSS: f32 = 4.0;
        const ROWS: f32 = 6.0;
        const JOINT: f32 = 0.025; // of a slab's height
        let cell = |u: f32, v: f32| {
            let row = (v * ROWS).floor();
            let shift = unit_f32(hash_cell2(seed ^ 0x5A1B, 0, row as i32)) * 0.6 + 0.2;
            let x = u * ACROSS + if row as i32 % 2 == 0 { 0.0 } else { shift };
            let col = x.floor().rem_euclid(ACROSS);
            let (fx, fy) = (x.fract(), (v * ROWS).fract());
            // Distance to the nearest joint in slab heights (a slab is 1.5 times as long as tall).
            let edge = (fx.min(1.0 - fx) * ROWS / ACROSS).min(fy.min(1.0 - fy));
            (col as i32, row as i32, edge)
        };
        let heights = grid(size, |u, v| {
            let (col, row, edge) = cell(u, v);
            let tilt = 0.15 * unit_f32(hash_cell2(seed ^ 0x711, col, row));
            let inset = smoothstep(JOINT * 0.5, JOINT * 1.5, edge);
            inset * (0.7 + tilt) + 0.15 * fbm(seed ^ 0xB2, u, v, 48, 3)
        });
        let colours = grid(size, |u, v| {
            let (col, row, edge) = cell(u, v);
            let stone = unit_f32(hash_cell2(seed, col, row));
            let worn = unit_f32(hash_cell2(seed ^ 0x3E3, col, row));
            let slab = mix3([0.64, 0.60, 0.53], [0.72, 0.68, 0.60], stone);
            let slab = mix3(slab, [0.55, 0.52, 0.47], worn * worn * 0.5);
            let grain = 0.92 + 0.16 * fbm(seed ^ 0x6A1, u, v, 96, 2);
            let blot = 0.94 + 0.12 * fbm(seed ^ 0xB10, u, v, 6, 3);
            let slab = slab.map(|c| c * grain * blot);
            mix3(
                [0.30, 0.29, 0.27],
                slab,
                smoothstep(JOINT * 0.5, JOINT * 1.5, edge),
            )
        });
        [
            albedo_texture("paving albedo", size, colours),
            normal_texture("paving normal", size, &heights, size as f32 / 96.0),
        ]
    })
}

/// Asphalt: a dark binder with light aggregate showing through, worn paler in broad patches.
pub fn asphalt(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-asphalt", &(seed, size), || {
        let heights = grid(size, |u, v| {
            let stones = fbm(seed ^ 0xA66, u, v, 160, 2);
            0.3 * smoothstep(0.55, 0.7, stones) + 0.7 * fbm(seed, u, v, 40, 3)
        });
        let colours = grid(size, |u, v| {
            let stones = fbm(seed ^ 0xA66, u, v, 160, 2);
            let aggregate = smoothstep(0.58, 0.72, stones);
            let wear = fbm(seed ^ 0x3EA, u, v, 4, 4);
            let base = 0.17 + 0.05 * wear;
            let c = base + 0.05 * aggregate;
            [c, c * 0.98, c * 0.95]
        });
        [
            albedo_texture("asphalt albedo", size, colours),
            normal_texture("asphalt normal", size, &heights, size as f32 / 512.0),
        ]
    })
}

/// Bays across and floors up in one repeat of [`facade`]'s textures.
pub const FACADE_CELLS: u32 = 4;

/// A facade over [`FACADE_CELLS`] bays and floors (D-059's city): pale plaster, each bay's
/// window recessed with its frame and sill, louvred shutters either side (closed over the
/// window in about a quarter of them), a string course at each floor line. `u` runs across the
/// bays, `v` down the floors; the row's colour tints it (the plaster's render). The third
/// texture is the windows lit at night, `lit` of those open (the city plan's share of the hour),
/// warm or cool: an emissive map.
pub fn facade(seed: u64, size: u32, lit: f32) -> [TextureData; 3] {
    kept("texture-facade", &(seed, size, lit), || {
        let cells = FACADE_CELLS as f32;
        // A cell's index and the place inside it.
        let cell = |u: f32, v: f32| {
            let (x, y) = (u * cells, v * cells);
            (x.floor() as i32, y.floor() as i32, x.fract(), y.fract())
        };
        let closed = |cx: i32, cy: i32| unit_f32(hash_cell2(seed ^ 0xC105, cx, cy)) < 0.25;
        let share = lit;
        let lit = |cx: i32, cy: i32| unit_f32(hash_cell2(seed ^ 0x117, cx, cy)) < share;
        let window = |u: f32, v: f32| (0.30..0.70).contains(&u) && (0.20..0.78).contains(&v);
        let frame = |u: f32, v: f32| (0.28..0.72).contains(&u) && (0.18..0.80).contains(&v);
        let shutter = |u: f32, v: f32| {
            ((0.17..0.28).contains(&u) || (0.72..0.83).contains(&u)) && (0.18..0.80).contains(&v)
        };
        let sill = |u: f32, v: f32| (0.26..0.74).contains(&u) && (0.80..0.83).contains(&v);
        let course = |v: f32| v > 0.95;
        let slats = |v: f32| ((v * 60.0).fract() - 0.5).abs();
        let heights = grid(size, |u, v| {
            let (cx, cy, fu, fv) = cell(u, v);
            let grain = 0.08 * fbm(seed ^ 0xFA, u, v, 32, 3);
            if window(fu, fv) && closed(cx, cy) {
                0.1 + 0.1 * slats(fv)
            } else if window(fu, fv) {
                -0.8
            } else if frame(fu, fv) {
                -0.3
            } else if shutter(fu, fv) && !closed(cx, cy) {
                0.15 + 0.1 * slats(fv)
            } else if sill(fu, fv) || course(fv) {
                0.35
            } else {
                grain
            }
        });
        let colours = grid(size, |u, v| {
            let (cx, cy, fu, fv) = cell(u, v);
            let grime = 0.9 + 0.15 * fbm(seed ^ 0x6E1, u, v, 16, 3);
            let shutter_colour = |fv: f32| {
                let slat = 0.85 + 0.15 * f32::from(u8::from((fv * 60.0).fract() > 0.5));
                [0.20 * slat, 0.30 * slat, 0.25 * slat]
            };
            if window(fu, fv) && closed(cx, cy) {
                shutter_colour(fv)
            } else if window(fu, fv) {
                // Glass: dark, a little lighter at the top where it catches the sky.
                mix3(
                    [0.03, 0.04, 0.05],
                    [0.10, 0.12, 0.14],
                    1.0 - (fv - 0.2) / 0.58,
                )
            } else if frame(fu, fv) {
                [0.85, 0.85, 0.82]
            } else if shutter(fu, fv) && !closed(cx, cy) {
                shutter_colour(fv)
            } else if sill(fu, fv) || course(fv) {
                [0.88, 0.86, 0.80]
            } else {
                [0.80 * grime, 0.79 * grime, 0.76 * grime]
            }
        });
        let lights = grid(size, |u, v| {
            let (cx, cy, fu, fv) = cell(u, v);
            if window(fu, fv) && !closed(cx, cy) && lit(cx, cy) {
                let warm = unit_f32(hash_cell2(seed ^ 0x3A2, cx, cy));
                // Warm interiors mostly, a few cooler; a little dimmer towards the window's foot.
                let c = mix3(
                    [1.0, 0.72, 0.42],
                    [0.85, 0.85, 0.9],
                    (warm - 0.75).max(0.0) * 4.0,
                );
                c.map(|k| k * (0.75 + 0.25 * (1.0 - fv)))
            } else {
                [0.0; 3]
            }
        });
        [
            albedo_texture("facade albedo", size, colours),
            normal_texture("facade normal", size, &heights, size as f32 / 192.0),
            albedo_texture("facade lights", size, lights),
        ]
    })
}

/// The lit shopfronts at night: [`shopfront`]'s glazing as an emissive map.
pub fn shopfront_lights(size: u32) -> TextureData {
    kept("texture-shopfront_lights", &size, || {
        let glass = |u: f32, v: f32| (0.09..0.91).contains(&u) && (0.22..0.93).contains(&v);
        let colours = grid(size, |u, v| {
            if glass(u, v) && !(0.495..0.505).contains(&u) {
                [1.0, 0.82, 0.6]
            } else {
                [0.0; 3]
            }
        });
        albedo_texture("shopfront lights", size, colours)
    })
}

/// A ground floor's bay of shopfront (D-059's city): a fascia band, a tall glazed front between
/// stone piers, a stone plinth. `u` across the bay, `v` down the floor.
pub fn shopfront(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-shopfront", &(seed, size), || {
        let pier = |u: f32| !(0.07..0.93).contains(&u);
        let fascia = |v: f32| v < 0.17;
        let glass = |u: f32, v: f32| (0.09..0.91).contains(&u) && (0.22..0.93).contains(&v);
        let mullion = |u: f32| (0.495..0.505).contains(&u);
        let heights = grid(size, |u, v| {
            if pier(u) || v > 0.95 {
                0.3 + 0.05 * fbm(seed ^ 0x5701, u, v, 32, 2)
            } else if glass(u, v) && !mullion(u) {
                -0.6
            } else {
                0.0
            }
        });
        let colours = grid(size, |u, v| {
            let stone =
                [0.78, 0.74, 0.66].map(|c| c * (0.9 + 0.15 * fbm(seed ^ 0x5702, u, v, 32, 3)));
            if pier(u) || v > 0.95 {
                stone
            } else if fascia(v) {
                [0.16, 0.24, 0.20]
            } else if glass(u, v) && !mullion(u) {
                // A lit shop's warm interior behind the glass, darker low down.
                mix3([0.20, 0.16, 0.11], [0.06, 0.06, 0.07], (v - 0.22) / 0.71)
            } else {
                [0.22, 0.22, 0.22]
            }
        });
        [
            albedo_texture("shopfront albedo", size, colours),
            normal_texture("shopfront normal", size, &heights, size as f32 / 48.0),
        ]
    })
}

/// Ground: short grass with patches of bare soil.
pub fn grass(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-grass", &(seed, size), || {
        let heights = grid(size, |u, v| fbm(seed ^ 0x6A55, u, v, 32, 4));
        let colours = grid(size, |u, v| {
            let patch = smoothstep(0.6, 0.78, fbm(seed, u, v, 4, 5)) * 0.3;
            let blade = fbm(seed ^ 0xB1AD, u, v, 128, 2);
            let tint = fbm(seed ^ 0x7147, u, v, 8, 3);
            let grass = mix3([0.05, 0.09, 0.025], [0.10, 0.13, 0.04], tint);
            let grass = grass.map(|c| c * (0.7 + 0.6 * blade));
            let soil = [0.13, 0.10, 0.07].map(|c| c * (0.8 + 0.4 * blade));
            mix3(grass, soil, patch)
        });
        [
            albedo_texture("grass albedo", size, colours),
            normal_texture("grass normal", size, &heights, size as f32 / 96.0),
        ]
    })
}

/// The nearest of `cells × cells` jittered points to texture coordinates `(u, v)` (periodic):
/// its distance and the second nearest's, in cells, its cell, and the offset from `(u, v)` to it
/// in cells.
fn worley(seed: u64, u: f32, v: f32, cells: u32) -> (f32, f32, (i32, i32), [f32; 2]) {
    let (x, y) = (u * cells as f32, v * cells as f32);
    let (cx, cy) = (x.floor() as i32, y.floor() as i32);
    let p = cells as i32;
    let mut best = (f32::MAX, f32::MAX, (0, 0), [0.0; 2]);
    for j in -1..=1 {
        for i in -1..=1 {
            let cell = ((cx + i).rem_euclid(p), (cy + j).rem_euclid(p));
            let px = (cx + i) as f32 + 0.1 + 0.8 * unit_f32(hash_cell2(seed, cell.0, cell.1));
            let py =
                (cy + j) as f32 + 0.1 + 0.8 * unit_f32(hash_cell2(seed ^ 0x51DE, cell.0, cell.1));
            let (dx, dy) = (px - x, py - y);
            let d = (dx * dx + dy * dy).sqrt();
            if d < best.0 {
                best = (d, best.0, cell, [dx, dy]);
            } else if d < best.1 {
                best.1 = d;
            }
        }
    }
    best
}

/// A river's bed of rounded cobbles and pebbles (#118): grey, brown and ochre stones packed
/// together, dark sand and silt in the gaps between them.
pub fn gravel(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-gravel", &(seed, size), || {
        // A stone's rise from the gap: rounded, highest at its middle.
        let stones = |u: f32, v: f32, cells: u32, salt: u64| {
            let (f1, f2, cell, _) = worley(seed ^ salt, u, v, cells);
            let edge = f2 - f1;
            (smoothstep(0.0, 0.35, edge).sqrt(), edge, cell)
        };
        let heights = grid(size, |u, v| {
            let (cobble, _, _) = stones(u, v, 20, 0xC0B);
            let (pebble, _, _) = stones(u, v, 56, 0x9EB);
            cobble.max(0.55 * pebble) + 0.05 * fbm(seed ^ 0x6A1, u, v, 64, 2)
        });
        let colours = grid(size, |u, v| {
            let (cobble, edge, cell) = stones(u, v, 20, 0xC0B);
            let (pebble, small_edge, small) = stones(u, v, 56, 0x9EB);
            let tone = |cell: (i32, i32), salt: u64| {
                let h = hash_cell2(seed ^ salt, cell.0, cell.1);
                let kind = unit_f32(h);
                let light = 0.75 + 0.5 * unit_f32(h.rotate_left(17));
                let colour = if kind < 0.5 {
                    [0.30, 0.30, 0.29]
                } else if kind < 0.8 {
                    [0.33, 0.27, 0.21]
                } else {
                    [0.40, 0.32, 0.20]
                };
                colour.map(|c| c * light)
            };
            let grain = 0.85 + 0.3 * fbm(seed ^ 0x6A11, u, v, 128, 2);
            let gap = [0.08, 0.07, 0.055];
            let small_stone = mix3(gap, tone(small, 0x9EB), smoothstep(0.02, 0.1, small_edge));
            let under = mix3(gap, small_stone, f32::from(u8::from(pebble > 0.2)));
            let big = tone(cell, 0xC0B).map(|c| c * (0.8 + 0.2 * cobble));
            mix3(under, big, smoothstep(0.03, 0.1, edge)).map(|c| c * grain)
        });
        [
            albedo_texture("gravel albedo", size, colours),
            normal_texture("gravel normal", size, &heights, size as f32 / 40.0),
        ]
    })
}

/// A shingle beach (#128): rounded, flattened pebbles of grey, blue-grey and brown stone with
/// the odd white quartz, worn smooth by the waves, lying apart on coarse sand. Not the river
/// bed's packed cobbles ([`gravel`]), which read as paving on a beach.
pub fn shingle(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-shingle", &(seed, size), || {
        // A pebble: an ellipse round its cell's point, turned and stretched by the cell's hash,
        // domed; 0 outside it.
        let pebble = |u: f32, v: f32, cells: u32, salt: u64| {
            let (_, _, cell, d) = worley(seed ^ salt, u, v, cells);
            let h = hash_cell2(seed ^ salt ^ 0x7E, cell.0, cell.1);
            let angle = unit_f32(h) * std::f32::consts::PI;
            let stretch = 1.0 + 0.6 * unit_f32(h.rotate_left(11));
            let radius = 0.36 + 0.12 * unit_f32(h.rotate_left(23));
            let (c, s) = (angle.cos(), angle.sin());
            let (a, b) = (d[0] * c + d[1] * s, -d[0] * s + d[1] * c);
            let r = (a / stretch).hypot(b * stretch) / radius;
            ((1.0 - r * r).max(0.0).sqrt(), cell)
        };
        let heights = grid(size, |u, v| {
            let (big, _) = pebble(u, v, 18, 0x5B1);
            let (small, _) = pebble(u, v, 41, 0x5B2);
            big.max(0.6 * small) + 0.03 * fbm(seed ^ 0x5B3, u, v, 128, 2)
        });
        let colours = grid(size, |u, v| {
            let tone = |cell: (i32, i32), salt: u64| {
                let h = hash_cell2(seed ^ salt, cell.0, cell.1);
                let kind = unit_f32(h);
                let light = 0.8 + 0.4 * unit_f32(h.rotate_left(17));
                let colour = if kind < 0.35 {
                    [0.42, 0.42, 0.41]
                } else if kind < 0.6 {
                    [0.35, 0.38, 0.42]
                } else if kind < 0.82 {
                    [0.45, 0.38, 0.3]
                } else if kind < 0.95 {
                    [0.24, 0.24, 0.24]
                } else {
                    [0.72, 0.7, 0.66]
                };
                colour.map(|c| c * light)
            };
            let (big, big_cell) = pebble(u, v, 18, 0x5B1);
            let (small, small_cell) = pebble(u, v, 41, 0x5B2);
            let grain = 0.85 + 0.3 * fbm(seed ^ 0x5B4, u, v, 128, 2);
            let sand = [0.38, 0.34, 0.27].map(|c| c * grain);
            // Each stone darker towards its rim, where it meets the sand.
            let stone = |dome: f32, cell, salt| tone(cell, salt).map(|c| c * (0.75 + 0.25 * dome));
            let under = mix3(
                sand,
                stone(small, small_cell, 0x5B2),
                smoothstep(0.0, 0.15, small),
            );
            mix3(
                under,
                stone(big, big_cell, 0x5B1),
                smoothstep(0.0, 0.12, big),
            )
        });
        [
            albedo_texture("shingle albedo", size, colours),
            normal_texture("shingle normal", size, &heights, size as f32 / 40.0),
        ]
    })
}

/// Granite (#129, D-042): the island's hills, coarse-grained, grey to pink, specked with pink
/// feldspar, white quartz and black mica; weathered smooth into slabs, crossed by the odd
/// curved sheet joint, stained by lichen.
pub fn granite(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-granite", &(seed, size), || {
        // The sheet joints: a few curved cracks, where a slow noise crosses its middle.
        let joint = |u: f32, v: f32| {
            let s = fbm(seed ^ 0x6A7, u, v, 2, 3);
            1.0 - smoothstep(0.0, 0.012, (s - 0.5).abs())
        };
        let heights = grid(size, |u, v| {
            let slab = fbm(seed, u, v, 3, 4);
            let grain = fbm(seed ^ 0x61A, u, v, 128, 1);
            0.7 * slab + 0.06 * grain - 0.25 * joint(u, v)
        });
        let colours = grid(size, |u, v| {
            let (_, _, cell, _) = worley(seed ^ 0x6C2, u, v, 160);
            let h = hash_cell2(seed ^ 0x6C2, cell.0, cell.1);
            let kind = unit_f32(h);
            // The grains: feldspar, quartz, mica, in a grey-pink groundmass.
            let grain = if kind < 0.3 {
                [0.62, 0.46, 0.42]
            } else if kind < 0.5 {
                [0.72, 0.71, 0.69]
            } else if kind < 0.58 {
                [0.1, 0.1, 0.1]
            } else {
                [0.5, 0.47, 0.45]
            };
            let lichen = smoothstep(0.55, 0.75, fbm(seed ^ 0x11C, u, v, 6, 4));
            let weather = 0.85 + 0.3 * fbm(seed ^ 0x3EA, u, v, 4, 4);
            let stained = mix3(grain, [0.36, 0.37, 0.33], 0.6 * lichen);
            stained.map(|c| c * weather * (1.0 - 0.5 * joint(u, v)))
        });
        [
            albedo_texture("granite albedo", size, colours),
            normal_texture("granite normal", size, &heights, size as f32 / 32.0),
        ]
    })
}

/// Grus (#135, D-042): the coarse sand granite rots into on its gentle ground. Loose grains of
/// pink feldspar, white quartz and black mica on a buff to ochre ground, small angular pieces of
/// the granite lying on it, and the odd tuft of dry grass.
pub fn grus(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-grus", &(seed, size), || {
        // A piece of granite: a tilted face round its cell's point, a third of the cells holding one.
        let piece = |u: f32, v: f32| {
            let (f1, f2, cell, offset) = worley(seed ^ 0x6C5, u, v, 22);
            let h = hash_cell2(seed ^ 0x6C6, cell.0, cell.1);
            let (a, b) = (unit_f32(h) - 0.5, unit_f32(h.rotate_left(23)) - 0.5);
            let size = 0.18 + 0.2 * unit_f32(h.rotate_left(41));
            let on = unit_f32(h.rotate_left(7)) < 0.35;
            let inside = if on {
                smoothstep(size, size - 0.06, f1) * smoothstep(0.0, 0.08, f2 - f1)
            } else {
                0.0
            };
            let face = 0.7 + 0.6 * (a * offset[0] + b * offset[1]);
            (inside, face, h)
        };
        let tuft = |u: f32, v: f32| smoothstep(0.62, 0.72, fbm(seed ^ 0x7F7, u, v, 10, 3));
        let heights = grid(size, |u, v| {
            let (inside, face, _) = piece(u, v);
            let sand = 0.12 * fbm(seed ^ 0x6A1, u, v, 160, 2) + 0.2 * fbm(seed, u, v, 6, 3);
            sand + 0.5 * inside * face + 0.15 * tuft(u, v) * fbm(seed ^ 0x7F8, u, v, 96, 1)
        });
        let colours = grid(size, |u, v| {
            // The grains, each a cell of a fine lattice: feldspar, quartz, mica, or the ground's.
            let (_, _, cell, _) = worley(seed ^ 0x6C2, u, v, 140);
            let kind = unit_f32(hash_cell2(seed ^ 0x6C2, cell.0, cell.1));
            let ground = mix3(
                [0.56, 0.47, 0.36],
                [0.62, 0.5, 0.42],
                smoothstep(0.35, 0.65, fbm(seed ^ 0xB0F, u, v, 4, 3)),
            );
            let grain = if kind < 0.18 {
                [0.68, 0.5, 0.43]
            } else if kind < 0.3 {
                [0.78, 0.76, 0.72]
            } else if kind < 0.35 {
                [0.12, 0.11, 0.1]
            } else {
                ground
            };
            let shade = 0.88 + 0.24 * fbm(seed ^ 0x6A1, u, v, 160, 2);
            let sand = grain.map(|c| c * shade);
            let (inside, face, h) = piece(u, v);
            let light = 0.8 + 0.3 * unit_f32(h.rotate_left(13));
            let stone = [0.56, 0.51, 0.48].map(|c| c * light * (0.85 + 0.25 * face));
            let dry = mix3(
                [0.42, 0.37, 0.22],
                [0.55, 0.49, 0.3],
                fbm(seed ^ 0x7F8, u, v, 96, 1),
            );
            mix3(mix3(sand, stone, inside), dry, 0.8 * tuft(u, v))
        });
        [
            albedo_texture("grus albedo", size, colours),
            normal_texture("grus normal", size, &heights, size as f32 / 40.0),
        ]
    })
}

/// Limestone (#129, D-042): the island's low ground and sea cliffs, the old reefs raised with
/// it. Pale cream-grey, fine-grained, pitted where the rain dissolves it, blotched grey and
/// darker where it weathers.
pub fn limestone(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-limestone", &(seed, size), || {
        let pits = |u: f32, v: f32| smoothstep(0.68, 0.78, fbm(seed ^ 0x917, u, v, 48, 2));
        let heights = grid(size, |u, v| {
            0.6 * fbm(seed, u, v, 4, 5) + 0.1 * fbm(seed ^ 0xF17, u, v, 64, 2) - 0.3 * pits(u, v)
        });
        let colours = grid(size, |u, v| {
            let blotch = fbm(seed ^ 0xB10, u, v, 5, 4);
            let grain = fbm(seed ^ 0x6A1, u, v, 128, 1);
            let cream = [0.74, 0.71, 0.63];
            let grey = [0.56, 0.56, 0.54];
            let c = mix3(cream, grey, smoothstep(0.45, 0.75, blotch));
            let shade = (0.92 + 0.12 * (grain - 0.5)) * (1.0 - 0.45 * pits(u, v));
            c.map(|c| c * shade)
        });
        [
            albedo_texture("limestone albedo", size, colours),
            normal_texture("limestone normal", size, &heights, size as f32 / 48.0),
        ]
    })
}

/// Karst pavement (#129, D-042): the limestone's bare ground etched by the rain into blocks
/// (clints) a metre or two across, split by deep fissures (grikes) where moss and grass grow.
pub fn karst(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-karst", &(seed, size), || {
        // A block: its distance to the nearest fissure, the cells' edges, and its cell.
        let block = |u: f32, v: f32| {
            let (f1, f2, cell, _) = worley(seed ^ 0xC71, u, v, 6);
            (f2 - f1, cell)
        };
        let heights = grid(size, |u, v| {
            let (edge, _) = block(u, v);
            let top = smoothstep(0.0, 0.12, edge).sqrt();
            top + 0.08 * fbm(seed ^ 0x917, u, v, 48, 2)
        });
        let colours = grid(size, |u, v| {
            let (edge, cell) = block(u, v);
            let light = 0.85 + 0.25 * unit_f32(hash_cell2(seed ^ 0xC72, cell.0, cell.1));
            let pits = smoothstep(0.7, 0.8, fbm(seed ^ 0x917, u, v, 48, 2));
            let top = [0.72, 0.7, 0.63].map(|c| c * light * (1.0 - 0.4 * pits));
            let moss = mix3(
                [0.05, 0.07, 0.03],
                [0.16, 0.24, 0.08],
                fbm(seed ^ 0x305, u, v, 32, 2),
            );
            mix3(moss, top, smoothstep(0.03, 0.09, edge))
        });
        [
            albedo_texture("karst albedo", size, colours),
            normal_texture("karst normal", size, &heights, size as f32 / 24.0),
        ]
    })
}

/// Scree (#118): broken rock fallen from the walls above, angular fragments of pale grey stone,
/// each a flat face tilted its own way, dark in the cracks between them.
pub fn scree(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-scree", &(seed, size), || {
        // A fragment's face: a plane through its point, tilted by its cell's hash, sunk into the
        // cracks between fragments.
        let fragment = |u: f32, v: f32, cells: u32, salt: u64| {
            let (f1, f2, cell, offset) = worley(seed ^ salt, u, v, cells);
            let h = hash_cell2(seed ^ salt ^ 0x7117, cell.0, cell.1);
            let (a, b) = (unit_f32(h) - 0.5, unit_f32(h.rotate_left(23)) - 0.5);
            let face = 0.6 + 0.5 * (a * offset[0] + b * offset[1]);
            let crack = smoothstep(0.0, 0.12, f2 - f1);
            (face * crack, f2 - f1, cell, f1)
        };
        let heights = grid(size, |u, v| {
            let (big, _, _, _) = fragment(u, v, 14, 0x5C2);
            let (small, _, _, _) = fragment(u, v, 40, 0x5C3);
            big.max(0.6 * small)
        });
        let colours = grid(size, |u, v| {
            let (big, edge, cell, _) = fragment(u, v, 14, 0x5C2);
            let (small, small_edge, small_cell, _) = fragment(u, v, 40, 0x5C3);
            let tone = |cell: (i32, i32), salt: u64| {
                let h = hash_cell2(seed ^ salt, cell.0, cell.1);
                let grey = 0.36 + 0.18 * unit_f32(h);
                let warm = 0.04 * unit_f32(h.rotate_left(11));
                [grey + warm, grey + 0.5 * warm, grey * 0.96]
            };
            let grain = 0.85 + 0.3 * fbm(seed ^ 0x5C4, u, v, 96, 2);
            let crack = [0.07, 0.065, 0.06];
            let chips = mix3(
                crack,
                tone(small_cell, 0x5C3),
                smoothstep(0.01, 0.06, small_edge),
            );
            let under = mix3(crack, chips, f32::from(u8::from(small > 0.15)));
            let face = tone(cell, 0x5C2).map(|c| c * (0.75 + 0.35 * big));
            mix3(under, face, smoothstep(0.02, 0.07, edge)).map(|c| c * grain)
        });
        [
            albedo_texture("scree albedo", size, colours),
            normal_texture("scree normal", size, &heights, size as f32 / 48.0),
        ]
    })
}

/// Scrub on steep ground (#118): rounded shrubs, seven across a repeat, each its own shade of
/// dark green, olive or blue-green, their leaves breaking their outline, over stony soil darker
/// in their shade.
pub fn scrub(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-scrub", &(seed, size), || {
        const SHRUBS: u32 = 7;
        // The nearest shrub: how far inside its crown a point is (1 at its heart, 0 at its edge,
        // below 0 outside), and its hash.
        let crown = |u: f32, v: f32| {
            let (f1, _, cell, _) = worley(seed, u, v, SHRUBS);
            let h = hash_cell2(seed ^ 0xC20, cell.0, cell.1);
            let radius = 0.42 + 0.22 * unit_f32(h);
            let ragged = 0.16 * (fbm(seed ^ 0x1EAF, u, v, 64, 2) - 0.5);
            (1.0 - f1 / (radius + ragged), h)
        };
        let leaves = |u: f32, v: f32| {
            let (f1, _, _, _) = worley(seed ^ 0x1EAF, u, v, 112);
            1.0 - smoothstep(0.0, 0.8, f1)
        };
        let heights = grid(size, |u, v| {
            let (c, _) = crown(u, v);
            let dome = c.max(0.0).sqrt();
            dome * (0.85 + 0.15 * leaves(u, v)) + 0.04 * fbm(seed ^ 0x5011, u, v, 48, 2)
        });
        let colours = grid(size, |u, v| {
            let (c, h) = crown(u, v);
            let kind = unit_f32(h.rotate_left(13));
            let green = if kind < 0.45 {
                [0.03, 0.062, 0.024]
            } else if kind < 0.75 {
                [0.058, 0.068, 0.026]
            } else {
                [0.03, 0.058, 0.044]
            };
            let light = 0.8 + 0.4 * unit_f32(h.rotate_left(29));
            let leaf = leaves(u, v);
            // Darker towards the crown's edge, where the leaves shade each other.
            let inner = 0.6 + 0.4 * c.max(0.0).sqrt();
            let foliage = green.map(|g| g * light * inner * (0.85 + 0.6 * leaf * leaf));
            let stone = fbm(seed ^ 0x5701, u, v, 32, 2);
            let soil = mix3(
                [0.11, 0.095, 0.075],
                [0.17, 0.16, 0.14],
                smoothstep(0.55, 0.7, stone),
            );
            // In the shrubs' shade near their crowns.
            let shade = 0.5 + 0.5 * smoothstep(0.0, 0.35, -c);
            mix3(soil.map(|s| s * shade), foliage, smoothstep(-0.03, 0.05, c))
        });
        [
            albedo_texture("scrub albedo", size, colours),
            normal_texture("scrub normal", size, &heights, size as f32 / 40.0),
        ]
    })
}

/// A wood's canopy seen from afar (D-113, the village's surroundings): a closed cover of rounded
/// crowns, twenty-four across a repeat, overlapping, each a near shade of a Mediterranean wood's
/// greens (a holm oak's dark green, a pine's blue-green, an olive's grey-green), lit from its top
/// and darker to its edge, with deep shade where the crowns part. No soil: at a tree's size the
/// scrub's stony gaps read as grey dots in rows.
pub fn canopy(seed: u64, size: u32) -> [TextureData; 2] {
    kept("texture-canopy", &(seed, size), || {
        const CROWNS: u32 = 24;
        // The nearest crown: how far inside it a point is (1 at its heart, 0 at its edge, below 0
        // past it) and its hash; the crowns overlap, so most points lie in one.
        let crown = |u: f32, v: f32| {
            let (f1, _, cell, _) = worley(seed, u, v, CROWNS);
            let h = hash_cell2(seed ^ 0xCA90, cell.0, cell.1);
            let radius = 0.62 + 0.28 * unit_f32(h);
            let ragged = 0.18 * (fbm(seed ^ 0x1EAF, u, v, 96, 2) - 0.5);
            (1.0 - f1 / (radius + ragged), h)
        };
        let leaves = |u: f32, v: f32| fbm(seed ^ 0x7EAF, u, v, 256, 2);
        let heights = grid(size, |u, v| {
            let (c, _) = crown(u, v);
            c.max(0.0).sqrt() * (0.85 + 0.15 * leaves(u, v))
        });
        let colours = grid(size, |u, v| {
            let (c, h) = crown(u, v);
            // The species' greens close together: seen nearly edge on, from the ground a few
            // hundred metres off, each crown's own green stretched into a wide patch, the far
            // woods in blotches like cobbles.
            let kind = unit_f32(h.rotate_left(11));
            let green = if kind < 0.5 {
                [0.031, 0.055, 0.024]
            } else if kind < 0.8 {
                [0.031, 0.056, 0.030]
            } else {
                [0.038, 0.057, 0.029]
            };
            let light = 0.9 + 0.2 * unit_f32(h.rotate_left(23));
            let inner = 0.8 + 0.2 * c.max(0.0).sqrt();
            let foliage = green.map(|g| g * light * inner * (0.85 + 0.3 * leaves(u, v)));
            // Where the crowns part, the shade under them: soft, a little darker than the crowns.
            // Near black, it outlined each crown, and edge on the far woods read as cobbles.
            let shade = green.map(|g| g * 0.6);
            mix3(shade, foliage, smoothstep(-0.15, 0.2, c))
        });
        [
            albedo_texture("canopy albedo", size, colours),
            normal_texture("canopy normal", size, &heights, size as f32 / 64.0),
        ]
    })
}

/// A floor to measure by (#156, the tank's bench): ten squares a repeat each way in two greys
/// (10 cm squares at a metre a repeat), a darker line on the repeat's edges (every metre) and a
/// fainter one through its middle; flat. Its mips keep it from shimmering at a slant.
pub fn checker(size: u32) -> [TextureData; 2] {
    const SQUARES: f32 = 10.0;
    let colours = grid(size, |u, v| {
        let parity = |t: f32| (t * SQUARES).floor() as i32 & 1;
        let odd = (parity(u) ^ parity(v)) as f32;
        let line = |t: f32, width: f32| 1.0 - smoothstep(0.0, width, t.min(1.0 - t));
        let metre = line(u, 0.006).max(line(v, 0.006));
        let half = line((u - 0.5).abs(), 0.003).max(line((v - 0.5).abs(), 0.003));
        let grey = (0.55 + 0.2 * odd) * (1.0 - 0.45 * metre) * (1.0 - 0.2 * half);
        [grey, grey, grey]
    });
    let heights = vec![0.0; (size * size) as usize];
    [
        albedo_texture("checker albedo", size, colours),
        normal_texture("checker normal", size, &heights, 1.0),
    ]
}

/// The sharpness room's floor (#159): eight squares a repeat each way (12.5 cm at a metre a
/// repeat), near black and near white, each square a whole number of texels at a power-of-two
/// `size`, so the squares' edges fall between texels; flat.
pub fn black_and_white(size: u32) -> [TextureData; 2] {
    const SQUARES: f32 = 8.0;
    let colours = grid(size, |u, v| {
        let parity = |t: f32| (t * SQUARES).floor() as i32 & 1;
        let grey = if parity(u) ^ parity(v) == 1 {
            0.8
        } else {
            0.03
        };
        [grey, grey, grey]
    });
    let heights = vec![0.0; (size * size) as usize];
    [
        albedo_texture("black and white albedo", size, colours),
        normal_texture("black and white normal", size, &heights, 1.0),
    ]
}

/// The quarters of the [`leaves`] atlas: the sprays a species' cards are cut from (#296: the
/// species data names its own, [`forge_flora::species::Look`]).
pub use forge_flora::species::LeafSpray;

/// A leaf or a twig of a spray, in its quarter's unit square (`v` down, the stem at the bottom).
struct Stroke {
    /// Where it starts (a leaf's stalk end, a twig's base).
    from: [f32; 2],
    /// Unit direction it grows.
    dir: [f32; 2],
    /// Its length.
    length: f32,
    /// Its half width at the widest (a twig's: all along).
    width: f32,
    /// A leaf's outline: half width `width · sin(π s)^shape` at `s` of its length; a twig's: 0.
    shape: f32,
    /// Lobes along a broad leaf's edge (0: smooth).
    lobes: f32,
    /// Linear colour (before the row's tint).
    colour: [f32; 3],
}

/// How far past a leaf's edge its shade falls on the leaves under it in the atlas, texels, and
/// how dark it makes them at the edge (#346, research/leaf-detail.md §1: darker overlaps).
const LEAF_SHADE: f32 = 2.5;
const LEAF_SHADE_DEPTH: f32 = 0.2;
/// How much lighter a leaf's secondary veins are, and how far its mottle goes either way (#346).
const LEAF_VEINS: f32 = 0.16;
const LEAF_MOTTLE: f32 = 0.2;
/// The most a leaf's normal leans its own way in [`leaf_normals`], the tangent of the angle
/// (#346, research/leaf-detail.md §2).
pub const LEAF_TILT: f32 = 0.45;
/// How much a leaf's halves fold up along its midrib in [`leaf_normals`], the tangent of the
/// angle.
pub const LEAF_FOLD: f32 = 0.3;

/// A leaf's colour from its random `r`: each leaf its own value and hue (#346,
/// research/leaf-detail.md §1), a third darker or lighter, some yellower, some bluer. A quarter
/// apart in value and one hue, the crowns read as cut-outs of one colour (the owner, 2026-10-22:
/// "the leaves have no details").
fn leaf_colour(r: f32) -> [f32; 3] {
    let shade = 0.64 + 0.36 * r;
    let yellow = unit_f32(hash_cell2(u64::from(r.to_bits()), 1, 9)) - 0.5;
    [
        shade * (0.97 + 0.14 * yellow),
        shade,
        shade * (0.9 - 0.16 * yellow),
    ]
}

/// One spray's strokes, the twigs first.
fn spray_strokes(seed: u64, spray: LeafSpray) -> Vec<Stroke> {
    let mut strokes = Vec::new();
    let mut n = 0_i32;
    let mut random = || {
        n += 1;
        unit_f32(hash_cell2(seed ^ ((spray.quarter() as u64) << 40), n, 7))
    };
    let rotate = |d: [f32; 2], a: f32| {
        let (s, c) = a.sin_cos();
        [d[0] * c - d[1] * s, d[0] * s + d[1] * c]
    };
    let twig = [0.42, 0.36, 0.28];
    // (leaf length, half width, outline, lobes, spacing along a twig, angle off the twig,
    // side twigs, their length, pairs (both sides at once), needles to a tuft)
    let (length, width, shape, lobes, spacing, angle, sides, side_length, pairs, tuft) = match spray
    {
        LeafSpray::Small => (0.13, 0.046, 0.6, 0.0, 0.045, 0.75, 9, 0.46, false, 0),
        LeafSpray::Broad => (0.24, 0.11, 0.5, 5.0, 0.11, 0.8, 5, 0.44, false, 0),
        LeafSpray::Needles => (0.18, 0.005, 0.25, 0.0, 0.055, 0.0, 8, 0.44, false, 13),
        LeafSpray::Narrow => (0.15, 0.025, 0.85, 0.0, 0.042, 0.62, 8, 0.44, true, 0),
    };
    let stem_from = [0.5, 0.98];
    let up = [0.0, -1.0];
    let stem_length = 0.86;
    // The twigs: the stem from just under the first side twig (a longer bare stem hung under
    // the cards as a thread), then side twigs left and right by turns, shorter towards the tip.
    let bare = 0.12;
    let mut twigs: Vec<([f32; 2], [f32; 2], f32)> = vec![(
        [stem_from[0], stem_from[1] - stem_length * bare],
        up,
        stem_length * (1.0 - bare),
    )];
    for k in 0..sides {
        let t = 0.18 + 0.62 * (k as f32 + 0.5) / sides as f32;
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        let at = [stem_from[0], stem_from[1] - stem_length * t];
        let dir = rotate(up, side * (0.75 + 0.35 * random()));
        let reach = side_length * (1.15 - 0.6 * t) * (0.85 + 0.3 * random());
        twigs.push((at, dir, reach));
    }
    for &(from, dir, reach) in &twigs {
        strokes.push(Stroke {
            from,
            dir,
            length: reach,
            width: if reach > 0.5 { 0.007 } else { 0.0045 },
            shape: 0.0,
            lobes: 0.0,
            colour: twig,
        });
    }
    let mut leaf = |at: [f32; 2], dir: [f32; 2], scale: f32, r: f32| {
        strokes.push(Stroke {
            from: at,
            dir,
            length: length * scale,
            width: width * scale,
            shape,
            lobes,
            colour: leaf_colour(r),
        });
    };
    for &(from, dir, reach) in &twigs {
        // Leaves from a sixth of the way along, alternating, or paired, or in tufts.
        let mut s = reach * 0.16 + spacing * random();
        let mut side = 1.0;
        while s < reach {
            let at = [from[0] + dir[0] * s, from[1] + dir[1] * s];
            let scale = 0.8 + 0.3 * random();
            if tuft > 0 {
                // A fan of needles round the shoot, forward-leaning.
                for k in 0..tuft {
                    let a = (k as f32 / (tuft - 1) as f32 - 0.5) * 2.4 + 0.15 * (random() - 0.5);
                    leaf(at, rotate(dir, a), scale, random());
                }
            } else if pairs {
                leaf(at, rotate(dir, angle), scale, random());
                leaf(at, rotate(dir, -angle), scale, random());
            } else {
                let a = side * (angle + 0.3 * (random() - 0.5));
                leaf(at, rotate(dir, a), scale, random());
                side = -side;
            }
            s += spacing * (0.85 + 0.3 * random());
        }
        // A leaf (or a tuft) at the tip.
        let tip = [from[0] + dir[0] * reach, from[1] + dir[1] * reach];
        if tuft > 0 {
            for k in 0..tuft {
                let a = (k as f32 / (tuft - 1) as f32 - 0.5) * 1.6;
                leaf(tip, rotate(dir, a), 1.0, random());
            }
        } else {
            leaf(tip, dir, 1.0, random());
        }
    }
    // Stretched about the stem's foot, across and up apart, to fill the square to its margins.
    let (mut wide, mut tall) = (1e-3_f32, 1e-3_f32);
    for s in &strokes {
        for p in [
            s.from,
            [
                s.from[0] + s.dir[0] * s.length,
                s.from[1] + s.dir[1] * s.length,
            ],
        ] {
            wide = wide.max((p[0] - stem_from[0]).abs() + s.width);
            tall = tall.max(stem_from[1] - p[1] + s.width);
        }
    }
    let (fx, fy) = (0.47 / wide, (stem_from[1] - 0.03) / tall);
    let place = |p: [f32; 2]| {
        [
            stem_from[0] + (p[0] - stem_from[0]) * fx,
            stem_from[1] + (p[1] - stem_from[1]) * fy,
        ]
    };
    for s in &mut strokes {
        let a = place(s.from);
        let b = place([
            s.from[0] + s.dir[0] * s.length,
            s.from[1] + s.dir[1] * s.length,
        ]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = (dx * dx + dy * dy).sqrt().max(1e-6);
        s.from = a;
        s.dir = [dx / length, dy / length];
        s.length = length;
        s.width *= fx.min(fy);
    }
    strokes
}

/// How many shoots of each spray the shoots' atlas paints ([`shoot_leaves`]).
pub use forge_flora::species::SHOOT_VARIANTS;

/// Where a shoot's stem starts in its cell's unit square, `v` down: as far over its card's `v1`
/// edge as the shoot's card reaches under its twig's tip (`forge_geom::flora::shoots`).
const SHOOT_FOOT: [f32; 2] = [0.5, 0.92];

/// A shoot's strokes in the shoots' atlas ([`shoot_leaves`]; the owner, 2026-10-31: the cards
/// cut from one spray read as one pattern stamped over the crown): a small branchlet of the
/// spray's leaves, each of the [`SHOOT_VARIANTS`] its own. A main shoot leaning and bending its
/// own way, side shoots off it at uneven places and angles, some branching again, and leaves
/// along each shoot's outer part as the species carries them: one at a node, each turned round
/// the shoot by the golden angle (oaks, planes); needles in pairs, the pairs turned so (pines);
/// or opposite pairs, each pair a quarter turn from the last (olives). Seen from the card's side,
/// a leaf turned towards or away from the viewer is shorter and closer to its shoot, and in front
/// of it or behind it; the youngest, at the tips, are smaller. Laid out in leaf lengths, then as
/// large as the square holds it: the strokes, and a leaf's length as a share of the square
/// ([`LeafSpray::shoots`] keeps it, to size the cards).
fn shoot_strokes(seed: u64, spray: LeafSpray, variant: u32) -> (Vec<Stroke>, f32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let cell = spray.quarter() * SHOOT_VARIANTS + variant;
    let mut n = 0_i32;
    let mut random = || {
        n += 1;
        unit_f32(hash_cell2(
            seed ^ 0x7368_6f6f ^ (u64::from(cell) << 40),
            n,
            13,
        ))
    };
    let golden = 2.4;
    // (a leaf's half width, outline and lobes, in leaf lengths; the main shoot's length; its side
    // shoots, fewest; the chance a side shoot branches again; where along a shoot the leaves
    // start; their spacing; their angle off the shoot; a stalk's length; leaves to a node, how
    // far round the shoot from each other, and the turn from one node to the next; leaves at a
    // shoot's tip)
    let (
        width,
        shape,
        lobes,
        stem,
        sides,
        again,
        start,
        spacing,
        angle,
        stalk,
        node,
        apart,
        turn,
        tip,
    ) = match spray {
        LeafSpray::Small => (
            0.25, 0.7, 0.0, 3.0, 5, 0.6, 0.15, 0.22, 0.85, 0.0, 1, 0.0, golden, 3,
        ),
        LeafSpray::Broad => (
            0.46, 0.5, 5.0, 1.6, 3, 0.3, 0.3, 0.45, 0.95, 0.4, 1, 0.0, golden, 1,
        ),
        LeafSpray::Needles => (
            0.028, 0.25, 0.0, 2.4, 4, 0.5, 0.15, 0.05, 0.75, 0.0, 2, 0.5, golden, 11,
        ),
        LeafSpray::Narrow => (
            0.15, 0.85, 0.0, 2.8, 5, 0.5, 0.15, 0.3, 0.7, 0.0, 2, PI, FRAC_PI_2, 2,
        ),
    };
    // A shoot: where it starts, its angle (up π/2), its length, its bend along it (its angle's
    // change from foot to tip) and its stem's half width in the square.
    struct Shoot {
        from: [f32; 2],
        angle: f32,
        length: f32,
        bend: f32,
        thick: f32,
    }
    // Where along a shoot and which way it goes there: an arc of even bend.
    let along = |sh: &Shoot, s: f32| -> ([f32; 2], f32) {
        let k = sh.bend / sh.length;
        let a = sh.angle + k * s;
        if k.abs() < 1e-4 {
            let (sin, cos) = sh.angle.sin_cos();
            ([sh.from[0] + cos * s, sh.from[1] + sin * s], a)
        } else {
            (
                [
                    sh.from[0] + (a.sin() - sh.angle.sin()) / k,
                    sh.from[1] + (sh.angle.cos() - a.cos()) / k,
                ],
                a,
            )
        }
    };
    // Kept within this much of straight up.
    let upright = |a: f32| a.clamp(FRAC_PI_2 - 1.3, FRAC_PI_2 + 1.3);
    let mut shoots = vec![Shoot {
        from: [0.0, 0.0],
        angle: FRAC_PI_2 + (random() - 0.5) * 0.5,
        length: stem * (0.85 + 0.3 * random()),
        bend: (random() - 0.5) * 0.9,
        thick: 0.007,
    }];
    // Side shoots off the main one at uneven places, mostly on alternate sides, turning back up
    // towards the light; some branch again off their own outer half.
    let mut parents = vec![0];
    let mut k = 0;
    while k < parents.len() {
        let (parent, main) = (parents[k], k == 0);
        let count = if main {
            sides + (random() * 2.99) as u32
        } else {
            u32::from(random() < again) + u32::from(random() < again * 0.4)
        };
        let mut side = if random() < 0.5 { 1.0 } else { -1.0 };
        for i in 0..count {
            let p = &shoots[parent];
            let t = if main {
                0.12 + 0.72 * (i as f32 + 0.2 + 0.6 * random()) / count as f32
            } else {
                0.35 + 0.4 * random()
            };
            let (from, a) = along(p, t * p.length);
            let shoot = Shoot {
                from,
                angle: upright(a + side * (0.5 + 0.55 * random())),
                length: p.length * (0.45 + 0.4 * random()) * (1.15 - 0.6 * t),
                bend: -side * (0.1 + 0.35 * random()),
                thick: p.thick * 0.7,
            };
            shoots.push(shoot);
            if main {
                parents.push(shoots.len() - 1);
            }
            if random() < 0.75 {
                side = -side;
            }
        }
        k += 1;
    }
    // Every stroke with how far in front of the shoots it lies, in leaf lengths, the stems at 0.
    let mut strokes: Vec<(f32, Stroke)> = Vec::new();
    let twig = [0.42, 0.36, 0.28];
    let stem_stroke = |from: [f32; 2], to: [f32; 2], thick: f32, depth: f32| {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let length = (dx * dx + dy * dy).sqrt().max(1e-6);
        (
            depth,
            Stroke {
                from,
                dir: [dx / length, dy / length],
                length,
                width: thick,
                shape: 0.0,
                lobes: 0.0,
                colour: twig,
            },
        )
    };
    let mut leaves = Vec::new();
    for sh in &shoots {
        for k in 0..4 {
            let (a, _) = along(sh, sh.length * k as f32 / 4.0);
            let (b, _) = along(sh, sh.length * (k + 1) as f32 / 4.0);
            strokes.push(stem_stroke(a, b, sh.thick, 0.0));
        }
        // A leaf at `s` along the shoot, `alpha` off it and turned `psi` round it from the
        // card's side, its size `scale`.
        let mut leaf = |s: f32, alpha: f32, psi: f32, scale: f32, r: f32| {
            let (at, a) = along(sh, s);
            let (d, p) = ([a.cos(), a.sin()], [-a.sin(), a.cos()]);
            let (across, ahead) = (alpha.sin() * psi.cos(), alpha.cos());
            let dir = [d[0] * ahead + p[0] * across, d[1] * ahead + p[1] * across];
            let seen = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt().max(1e-3);
            let dir = [dir[0] / seen, dir[1] / seen];
            let depth = alpha.sin() * psi.sin();
            let mut from = at;
            if stalk > 0.0 {
                let to = [
                    at[0] + dir[0] * stalk * scale * seen,
                    at[1] + dir[1] * stalk * scale * seen,
                ];
                leaves.push(stem_stroke(at, to, 0.003, depth - 1e-3));
                from = to;
            }
            leaves.push((
                depth,
                Stroke {
                    from,
                    dir,
                    length: scale * seen,
                    width: width * scale * (0.6 + 0.4 * psi.cos().abs()),
                    shape,
                    lobes,
                    colour: leaf_colour(r),
                },
            ));
        };
        let mut s = sh.length * start + spacing * random();
        let mut psi = random() * std::f32::consts::TAU;
        // Unevenly: closer towards the tip, where the year's leaves crowd, each step its own,
        // and a node here and there bare (the owner, 2026-10-31: a spray's leaves at even steps
        // along its twigs read as a pattern).
        while s < sh.length * 0.95 {
            let bare = random() < 0.12;
            for j in 0..node {
                let young = 1.0 - 0.3 * (s / sh.length).powi(2);
                let (alpha, psi, scale, r) = (
                    angle * (0.75 + 0.5 * random()),
                    psi + j as f32 * apart + 0.3 * (random() - 0.5),
                    (0.75 + 0.4 * random()) * young,
                    random(),
                );
                if !bare {
                    leaf(s, alpha, psi, scale, r);
                }
            }
            psi += turn + 0.5 * (random() - 0.5);
            s += spacing * (1.0 - 0.45 * s / sh.length) * (0.55 + 0.9 * random());
        }
        // The tip's leaves, younger, round it.
        for j in 0..tip {
            leaf(
                sh.length,
                angle * (0.25 + 0.4 * random()),
                psi + j as f32 * std::f32::consts::TAU / tip as f32 + 0.5 * (random() - 0.5),
                0.8 + 0.15 * random(),
                random(),
            );
        }
    }
    strokes.extend(leaves);
    // Behind first: each stroke paints over those before it.
    strokes.sort_by(|a, b| a.0.total_cmp(&b.0));
    // As large as the square holds it: across, up to the top and down to the bottom from the
    // foot.
    let (mut wide, mut high, mut low) = (1e-3_f32, 1e-3_f32, 1e-3_f32);
    for (_, s) in &strokes {
        let reach = if s.shape == 0.0 { 0.0 } else { s.width };
        for p in [
            s.from,
            [
                s.from[0] + s.dir[0] * s.length,
                s.from[1] + s.dir[1] * s.length,
            ],
        ] {
            wide = wide.max(p[0].abs() + reach);
            high = high.max(p[1] + reach);
            low = low.max(-p[1] + reach);
        }
    }
    let scale = (0.47 / wide)
        .min((SHOOT_FOOT[1] - 0.02) / high)
        .min((0.99 - SHOOT_FOOT[1]) / low);
    let strokes = strokes
        .into_iter()
        .map(|(_, mut s)| {
            s.from = [
                SHOOT_FOOT[0] + s.from[0] * scale,
                SHOOT_FOOT[1] - s.from[1] * scale,
            ];
            s.dir = [s.dir[0], -s.dir[1]];
            s.length *= scale;
            if s.shape != 0.0 {
                s.width *= scale;
            }
            s
        })
        .collect();
    (strokes, scale)
}

/// The shoots' atlas: [`SHOOT_VARIANTS`] shoots of each spray ([`shoot_strokes`]), in a row
/// each, the rows in the sprays' quarters' order, painted and finished as [`leaves`]. The twig
/// tips' shoots are cut from it (`forge_geom::flora::shoots`).
pub fn shoot_leaves(seed: u64, size: u32) -> TextureData {
    kept("texture-shoot-leaves", &(seed, size), || {
        let (texels, _) = paint_shoots(seed, size);
        filled_levels(texels, size, SHOOT_VARIANTS, "shoot leaves")
    })
}

/// The shoots' atlas's normals ([`shoot_leaves`]), as [`leaf_normals`].
pub fn shoot_leaf_normals(seed: u64, size: u32) -> TextureData {
    kept("texture-shoot-leaf-normals", &(seed, size), || {
        let (_, normals) = paint_shoots(seed, size);
        normal_levels(normals, size, "shoot leaf normals")
    })
}

fn paint_shoots(seed: u64, size: u32) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
    const { assert!(SHOOT_VARIANTS as usize == LeafSpray::ALL.len()) };
    paint_cells(seed, size, SHOOT_VARIANTS, |c| {
        shoot_strokes(
            seed,
            LeafSpray::ALL[(c / SHOOT_VARIANTS) as usize],
            c % SHOOT_VARIANTS,
        )
        .0
    })
}

/// The leaf cards' atlas (D-013): a spray of leaves in each quarter ([`LeafSpray`]), drawn
/// light grey to be tinted by its row, the alpha the share of a texel the leaves and twigs
/// cover (their edges anti-aliased over a texel), for an alpha test at a half. The empty texels
/// take the leaves' mean colour and the mips average the colour weighted by the alpha, so a far
/// card does not darken at its edges. Each mip's alpha is its texels' mean scaled per quarter
/// so the test keeps the share level 0 keeps (Castaño 2010).
pub fn leaves(seed: u64, size: u32) -> TextureData {
    kept("texture-leaves", &(seed, size), || {
        let (texels, _) = paint_leaves(seed, size);
        filled_levels(texels, size, 2, "leaves")
    })
}

/// A painted leaf atlas of `cells × cells` as [`leaves`] finishes it: the empty texels the
/// leaves' mean colour, the levels from [`cell_levels`].
fn filled_levels(
    mut texels: Vec<[f32; 4]>,
    size: u32,
    cells: u32,
    name: &'static str,
) -> TextureData {
    {
        let side = size as usize;
        // The empty texels take the covered ones' mean colour.
        let (mut sum, mut weight) = ([0.0_f32; 3], 0.0_f32);
        for t in &texels {
            for k in 0..3 {
                sum[k] += t[k] * t[3];
            }
            weight += t[3];
        }
        let mean = sum.map(|c| c / weight.max(1e-6));
        for t in &mut texels {
            let w = t[3];
            for k in 0..3 {
                t[k] = t[k] * w + mean[k] * (1.0 - w);
            }
        }
        debug_assert_eq!(texels.len(), side * side);
        cell_levels(texels, size, cells, name)
    }
}

/// The leaf cards' normal map (#346, research/leaf-detail.md §2), cut as [`leaves`]: each leaf
/// tilted its own way, up to [`LEAF_TILT`], and folded along its midrib by [`LEAF_FOLD`], each
/// twig rounded, in the atlas's tangent space (+y up the image, as glTF's). A card's leaves catch
/// the light each its own way instead of all as the card's bent normal. The mips average the
/// covered texels' normals without making them unit again: shorter where the leaves under a
/// texel lean apart, as the shading's Toksvig factor reads them.
pub fn leaf_normals(seed: u64, size: u32) -> TextureData {
    kept("texture-leaf-normals", &(seed, size), || {
        let (_, normals) = paint_leaves(seed, size);
        normal_levels(normals, size, "leaf normals")
    })
}

/// A painted leaf atlas's normals as [`leaf_normals`] finishes them.
fn normal_levels(mut normals: Vec<[f32; 4]>, size: u32, name: &'static str) -> TextureData {
    {
        // The empty texels face straight out.
        for t in &mut normals {
            let w = t[3];
            t[2] = t[2] * w + (1.0 - w);
        }
        let encode = |level: &[[f32; 4]]| {
            encode(level, |c| {
                [
                    to_byte(c[0] * 0.5 + 0.5),
                    to_byte(c[1] * 0.5 + 0.5),
                    to_byte(c[2] * 0.5 + 0.5),
                    255,
                ]
            })
        };
        let unit = |c: [f32; 4]| {
            let l = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt().max(1e-6);
            [c[0] / l, c[1] / l, c[2] / l, c[3]]
        };
        let first: Vec<[f32; 4]> = normals.iter().map(|&c| unit(c)).collect();
        let mut levels = vec![encode(&first)];
        let (mut current, mut side) = (first, size);
        while side > 1 {
            current = downsample(&current, side, |a, b, c, d| {
                let alpha = a[3] + b[3] + c[3] + d[3];
                let n = [0, 1, 2].map(|k| {
                    if alpha > 1e-6 {
                        (a[k] * a[3] + b[k] * b[3] + c[k] * c[3] + d[k] * d[3]) / alpha
                    } else {
                        (a[k] + b[k] + c[k] + d[k]) * 0.25
                    }
                });
                [n[0], n[1], n[2], alpha * 0.25]
            });
            side /= 2;
            levels.push(encode(&current));
        }
        TextureData {
            name: name.into(),
            size,
            height: size,
            srgb: false,
            levels,
        }
    }
}

/// The leaf atlas painted (D-013): a spray of leaves in each quarter ([`LeafSpray`]). Per texel,
/// the linear colour of what covers it with the share of it covered, and the normal of what
/// covers it in the atlas's tangent space ([`leaf_normals`]), not yet unit, with the same share.
fn paint_leaves(seed: u64, size: u32) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
    paint_cells(seed, size, 2, |q| {
        spray_strokes(seed, LeafSpray::ALL[q as usize])
    })
}

/// A leaf atlas of `cells × cells` squares painted, cell `c` (row by row from the top left) with
/// `strokes(c)` in its unit square ([`Stroke`]), as [`paint_leaves`] paints its quarters.
fn paint_cells(
    seed: u64,
    size: u32,
    cells: u32,
    strokes: impl Fn(u32) -> Vec<Stroke> + Sync,
) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
    {
        let side = size as usize;
        let half = size as f32 / cells as f32;
        // Each cell paints on a thread of its own: no stroke leaves its cell, so the cells come
        // out as one thread painting them in turn would leave them.
        let hs = side / cells as usize;
        let paint = |q: u32| {
            let (ox, oy) = ((q % cells) as usize * hs, (q / cells) as usize * hs);
            let mut quarter = vec![[0.0_f32; 4]; hs * hs];
            let mut bent = vec![[0.0_f32, 0.0, 1.0, 0.0]; hs * hs];
            let origin = [(q % cells) as f32 * half, (q / cells) as f32 * half];
            // A cell's unit square is `half` texels, inside a margin of 2 %.
            let scale = half * 0.96;
            let offset = [origin[0] + half * 0.02, origin[1] + half * 0.02];
            for (k, stroke) in strokes(q).into_iter().enumerate() {
                // Its own lean (#346): a direction and up to LEAF_TILT, in the image's x and y
                // (down); across it, the image's direction of `t` below.
                let h = hash_cell2(seed ^ 0x7469_6c74, q as i32, k as i32);
                let angle = unit_f32(h) * std::f32::consts::TAU;
                let lean = LEAF_TILT * (0.35 + 0.65 * unit_f32(hash_cell2(h, 1, 2)));
                let tilt = [angle.cos() * lean, angle.sin() * lean];
                let perp = [-stroke.dir[1], stroke.dir[0]];
                let from = [
                    offset[0] + stroke.from[0] * scale,
                    offset[1] + stroke.from[1] * scale,
                ];
                let (length, width) = (stroke.length * scale, stroke.width * scale);
                let to = [
                    from[0] + stroke.dir[0] * length,
                    from[1] + stroke.dir[1] * length,
                ];
                // A leaf's shade on those under it reaches past its edge (#346).
                let reach = width + 1.5 + if stroke.shape == 0.0 { 0.0 } else { LEAF_SHADE };
                let lo = [
                    (from[0].min(to[0]) - reach).floor().max(origin[0]) as usize,
                    (from[1].min(to[1]) - reach).floor().max(origin[1]) as usize,
                ];
                let hi = [
                    ((from[0].max(to[0]) + reach).ceil() as usize).min((origin[0] + half) as usize),
                    ((from[1].max(to[1]) + reach).ceil() as usize).min((origin[1] + half) as usize),
                ];
                for y in lo[1]..hi[1] {
                    for x in lo[0]..hi[0] {
                        let p = [x as f32 + 0.5 - from[0], y as f32 + 0.5 - from[1]];
                        // Along and across the stroke, in texels.
                        let s = p[0] * stroke.dir[0] + p[1] * stroke.dir[1];
                        let t = -p[0] * stroke.dir[1] + p[1] * stroke.dir[0];
                        let (distance, colour) = if stroke.shape == 0.0 {
                            // A twig: a capsule.
                            let along = s.clamp(0.0, length);
                            let d = ((s - along).powi(2) + t * t).sqrt() - width;
                            (d, stroke.colour)
                        } else {
                            let u = s / length;
                            if !(0.0..=1.0).contains(&u) {
                                continue;
                            }
                            let lobe = 1.0 + 0.14 * (stroke.lobes * std::f32::consts::PI * u).sin();
                            let w = width
                                * (std::f32::consts::PI * u).sin().max(0.0).powf(stroke.shape)
                                * lobe;
                            let across = t.abs() / width.max(1e-3);
                            // A lighter midrib, one half a shade darker (the leaf's fold).
                            let rib = if t.abs() < (width * 0.1).max(0.6) {
                                1.12
                            } else if t > 0.0 {
                                0.9
                            } else {
                                1.0
                            };
                            let edge = 1.0 - 0.12 * smoothstep(0.6, 1.0, across);
                            // Darker at its base, where it meets its twig and the leaves crowd.
                            let foot = 0.78 + 0.22 * smoothstep(0.0, 0.3, u);
                            // A broad enough leaf's secondary veins, from the midrib towards its
                            // tip and edge, and a faint mottle: what a leaf near the camera shows
                            // (#346; at a few metres both fall under a pixel).
                            let veins = if width > 3.0 {
                                let spacing = (length / 7.0).max(4.0);
                                let phase = (s - t.abs() * 0.9) / spacing;
                                let d = (phase - phase.round()).abs() * spacing;
                                1.0 + LEAF_VEINS
                                    * (1.0 - smoothstep(0.35, 1.1, d))
                                    * (1.0 - smoothstep(0.75, 0.95, across))
                            } else {
                                1.0
                            };
                            let mottle = 1.0
                                + LEAF_MOTTLE
                                    * (periodic_noise(
                                        seed ^ 0x6c65_6166,
                                        x as f32 * 0.12,
                                        y as f32 * 0.12,
                                        1 << 12,
                                    ) - 0.5);
                            let shade = rib * edge * foot * veins * mottle;
                            (t.abs() - w, stroke.colour.map(|c| c * shade))
                        };
                        let cover = (0.5 - distance).clamp(0.0, 1.0);
                        let texel = &mut quarter[(y - oy) * hs + (x - ox)];
                        if cover <= 0.0 {
                            // Just past a leaf's edge, the leaves already under it in its shade.
                            if stroke.shape != 0.0 && texel[3] > 0.0 && distance < 0.5 + LEAF_SHADE
                            {
                                let near = 1.0 - (distance - 0.5) / LEAF_SHADE;
                                for c in &mut texel[..3] {
                                    *c *= 1.0 - LEAF_SHADE_DEPTH * near;
                                }
                            }
                            continue;
                        }
                        // Its normal: a twig rounded across, a leaf leaning its own way and
                        // folded up along its midrib (in the image, then +y up).
                        let image = if stroke.shape == 0.0 {
                            let across = (t / width.max(1e-3)).clamp(-1.0, 1.0);
                            perp.map(|v| v * across * 0.8)
                        } else {
                            let fold = -t.signum()
                                * LEAF_FOLD
                                * smoothstep(0.0, 0.25, t.abs() / width.max(1e-3));
                            [tilt[0] + perp[0] * fold, tilt[1] + perp[1] * fold]
                        };
                        let length = (image[0] * image[0] + image[1] * image[1] + 1.0).sqrt();
                        let normal = [image[0] / length, -image[1] / length, 1.0 / length];
                        let a = cover + texel[3] * (1.0 - cover);
                        let n = &mut bent[(y - oy) * hs + (x - ox)];
                        for k in 0..3 {
                            texel[k] = (colour[k] * cover + texel[k] * texel[3] * (1.0 - cover))
                                / a.max(1e-6);
                            n[k] =
                                (normal[k] * cover + n[k] * texel[3] * (1.0 - cover)) / a.max(1e-6);
                        }
                        texel[3] = a;
                        n[3] = a;
                    }
                }
            }
            (quarter, bent)
        };
        let quarters: Vec<_> = std::thread::scope(|scope| {
            let paint = &paint;
            let painting: Vec<_> = (0..cells * cells)
                .map(|q| scope.spawn(move || paint(q)))
                .collect();
            painting
                .into_iter()
                .map(|p| p.join().expect("a leaf spray's painting"))
                .collect()
        });
        let mut texels = vec![[0.0_f32; 4]; side * side];
        let mut normals = vec![[0.0_f32, 0.0, 1.0, 0.0]; side * side];
        for (q, (quarter, bent)) in quarters.iter().enumerate() {
            let cells = cells as usize;
            let (ox, oy) = ((q % cells) * hs, (q / cells) * hs);
            for (r, (row, bent_row)) in quarter
                .chunks_exact(hs)
                .zip(bent.chunks_exact(hs))
                .enumerate()
            {
                texels[(oy + r) * side + ox..][..hs].copy_from_slice(row);
                normals[(oy + r) * side + ox..][..hs].copy_from_slice(bent_row);
            }
        }
        (texels, normals)
    }
}

/// A leaf atlas's levels from its painted texels ([`leaves`]'): sRGB, each mip's alpha scaled per
/// cell of `cells × cells` (its quarters) so the alpha test keeps the share of each cell level 0
/// keeps (Castaño 2010).
fn cell_levels(texels: Vec<[f32; 4]>, size: u32, cells: u32, name: &'static str) -> TextureData {
    {
        let encode = |level: &[[f32; 4]]| {
            encode(level, |c| {
                [
                    to_byte(linear_to_srgb(c[0])),
                    to_byte(linear_to_srgb(c[1])),
                    to_byte(linear_to_srgb(c[2])),
                    to_byte(c[3]),
                ]
            })
        };
        // The share of cell `q`'s texels an alpha test at a half keeps, the alpha times `scale`.
        let kept = |level: &[[f32; 4]], side: u32, q: u32, scale: f32| {
            let half = side / cells;
            let (x0, y0) = ((q % cells) * half, (q / cells) * half);
            let mut n = 0;
            for y in y0..y0 + half {
                for x in x0..x0 + half {
                    if level[(y * side + x) as usize][3] * scale >= 0.5 {
                        n += 1;
                    }
                }
            }
            n as f32 / (half * half) as f32
        };
        let cover: Vec<f32> = (0..cells * cells)
            .map(|q| kept(&texels, size, q, 1.0))
            .collect();
        let mut levels = vec![encode(&texels)];
        let (mut current, mut side) = (texels, size);
        while side > 1 {
            current = downsample(&current, side, |a, b, c, d| {
                let alpha = a[3] + b[3] + c[3] + d[3];
                let colour = [0, 1, 2].map(|k| {
                    if alpha > 1e-6 {
                        (a[k] * a[3] + b[k] * b[3] + c[k] * c[3] + d[k] * d[3]) / alpha
                    } else {
                        (a[k] + b[k] + c[k] + d[k]) * 0.25
                    }
                });
                [colour[0], colour[1], colour[2], alpha * 0.25]
            });
            side /= 2;
            // Each quarter's alpha scaled so the cards' alpha test keeps the share of it level 0
            // keeps (Castaño 2010's coverage-preserving mips): the plain means fall under the
            // cut-off as the leaves blur, and the far crowns thinned to their cores. The means stay
            // unscaled for the next level.
            let mut scaled = current.clone();
            if side >= cells {
                for q in 0..cells * cells {
                    let (mut lo, mut hi) = (0.25_f32, 16.0_f32);
                    for _ in 0..24 {
                        let mid = (lo * hi).sqrt();
                        if kept(&current, side, q, mid) < cover[q as usize] {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    let half = side / cells;
                    let (x0, y0) = ((q % cells) * half, (q / cells) * half);
                    for y in y0..y0 + half {
                        for x in x0..x0 + half {
                            let t = &mut scaled[(y * side + x) as usize];
                            t[3] = (t[3] * hi).min(1.0);
                        }
                    }
                }
            }
            levels.push(encode(&scaled));
        }
        TextureData {
            name: name.into(),
            size,
            height: size,
            srgb: true,
            levels,
        }
    }
}

/// What a model's image holds, which decides how its mips are made (#166, D-047).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageUse {
    /// sRGB colour (base colour, emissive): averaged in linear light.
    Color,
    /// A tangent-space normal map: the vectors averaged, the mips' means not renormalised
    /// (their length is the normals' variance, for Toksvig's factor, #331).
    Normal,
    /// Linear data (metalness, roughness, occlusion): averaged as stored.
    Data,
}

/// Texels a chunk of [`decode_image`]'s parallel work.
const DECODE_CHUNK: usize = 1 << 16;
/// The fewest rows of a mip a thread takes (a thread costs tens of microseconds to start).
const MIP_ROWS_PER_THREAD: usize = 16;

/// A model's encoded image (PNG or JPEG) as a texture with its mips, for `use`. A side that is
/// not a power of two is resampled up to the next one first, so every level halves exactly.
pub fn decode_image(name: &str, bytes: &[u8], usage: ImageUse) -> image::ImageResult<TextureData> {
    let rgba = image::load_from_memory(bytes)?.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(texture_from_rgba8(name, rgba.as_raw(), w, h, usage))
}

/// [`decode_image`] for an image already in memory: `rgba` holds `width` × `height` RGBA8
/// pixels, rows top to bottom, as `usage` reads them (sRGB colour, a tangent-space normal map,
/// linear data). A game's images made at load go through the same mips as a model's: a normal
/// map's keep the mean normal's length, which Toksvig's factor reads (#331).
///
/// # Panics
///
/// When `rgba` is not `width` × `height` × 4 bytes.
pub fn texture_from_rgba8(name: &str, rgba: &[u8], w: u32, h: u32, usage: ImageUse) -> TextureData {
    assert_eq!(
        rgba.len(),
        4 * w as usize * h as usize,
        "RGBA8, width × height"
    );
    let (pw, ph) = (w.next_power_of_two(), h.next_power_of_two());
    // Every texel, every level's encoding and every mip texel stands on its own, so they are
    // worked out in parallel, in chunks the threads share (#220: the planet's 16K colour map took
    // 7 s of one thread at every start), and each byte's value in linear light once. The same
    // bits as one thread texel by texel.
    let linear: [f32; 256] = std::array::from_fn(|b| srgb_to_linear(b as f32 / 255.0));
    let raw = rgba;
    let mut texels = vec![[0.0_f32; 4]; raw.len() / 4];
    par_chunks_mut(&mut texels, DECODE_CHUNK, 1, |i, chunk| {
        let first = 4 * i * DECODE_CHUNK;
        for (texel, p) in chunk.iter_mut().zip(raw[first..].as_chunks::<4>().0) {
            let c = [p[0], p[1], p[2], p[3]].map(|b| f32::from(b) / 255.0);
            *texel = match usage {
                ImageUse::Color => [
                    linear[usize::from(p[0])],
                    linear[usize::from(p[1])],
                    linear[usize::from(p[2])],
                    c[3],
                ],
                ImageUse::Normal => {
                    let n = normalize([0, 1, 2].map(|k| c[k] * 2.0 - 1.0));
                    [n[0], n[1], n[2], c[3]]
                }
                ImageUse::Data => c,
            };
        }
    });
    // Resampled in linear light (or as vectors), as the mips are averaged.
    if (pw, ph) != (w, h) {
        let linear =
            image::Rgba32FImage::from_raw(w, h, texels.concat()).expect("one texel per pixel");
        let resized =
            image::imageops::resize(&linear, pw, ph, image::imageops::FilterType::Triangle);
        texels = resized
            .pixels()
            .map(|p| match usage {
                ImageUse::Normal => {
                    let n = normalize([p.0[0], p.0[1], p.0[2]]);
                    [n[0], n[1], n[2], p.0[3]]
                }
                _ => p.0,
            })
            .collect();
    }
    let encode = |level: &[[f32; 4]]| -> Vec<u8> {
        let mut bytes = vec![0_u8; 4 * level.len()];
        par_chunks_mut(&mut bytes, 4 * DECODE_CHUNK, 1, |i, chunk| {
            let first = i * DECODE_CHUNK;
            for (out, c) in chunk.as_chunks_mut::<4>().0.iter_mut().zip(&level[first..]) {
                *out = match usage {
                    ImageUse::Color => [
                        to_byte(linear_to_srgb(c[0])),
                        to_byte(linear_to_srgb(c[1])),
                        to_byte(linear_to_srgb(c[2])),
                        to_byte(c[3]),
                    ],
                    ImageUse::Normal => [
                        to_byte(c[0] * 0.5 + 0.5),
                        to_byte(c[1] * 0.5 + 0.5),
                        to_byte(c[2] * 0.5 + 0.5),
                        to_byte(c[3]),
                    ],
                    ImageUse::Data => c.map(to_byte),
                };
            }
        });
        bytes
    };
    let mut levels = vec![encode(&texels)];
    let (mut current, mut width, mut height) = (texels, pw, ph);
    while width > 1 || height > 1 {
        let (nw, nh) = ((width / 2).max(1), (height / 2).max(1));
        let mut next = vec![[0.0_f32; 4]; (nw * nh) as usize];
        // A row a chunk.
        par_chunks_mut(&mut next, nw as usize, MIP_ROWS_PER_THREAD, |y, row| {
            let y = y as u32;
            for (x, texel) in (0..nw).zip(row.iter_mut()) {
                let at = |dx: u32, dy: u32| {
                    let (sx, sy) = ((2 * x + dx).min(width - 1), (2 * y + dy).min(height - 1));
                    current[(sy * width + sx) as usize]
                };
                let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
                // A normal map's mean is kept as it is, not renormalised (#331): its length,
                // shorter where the normals below it part, is how much they vary, and the
                // shading widens the highlight by it (Toksvig) instead of letting a groove too
                // fine for the pixel flicker.
                *texel = [0, 1, 2, 3].map(|k| (a[k] + b[k] + c[k] + d[k]) * 0.25);
            }
        });
        (current, width, height) = (next, nw, nh);
        levels.push(encode(&current));
    }
    TextureData {
        name: name.to_owned().into(),
        size: pw,
        height: ph,
        srgb: usage == ImageUse::Color,
        levels,
    }
}

/// A test texture for the mip check (`--mip-check`): level `k` is filled with `k / 16`, so a
/// trilinear sample returns the level of detail the sampler chose, over 16.
pub fn mip_ramp(size: u32) -> TextureData {
    let mut levels = Vec::new();
    let mut side = size;
    let mut level = 0_u32;
    loop {
        let value = to_byte(level as f32 / 16.0);
        levels.push(
            std::iter::repeat_n([value, value, value, 255], (side * side) as usize)
                .flatten()
                .collect(),
        );
        if side == 1 {
            break;
        }
        side /= 2;
        level += 1;
    }
    TextureData {
        name: "mip ramp".into(),
        size,
        height: size,
        srgb: false,
        levels,
    }
}

/// A decal's texture (D-074, `forge_render::decals`) from its linear colour and alpha per texel:
/// sRGB colour premultiplied by its alpha, each mip the plain average of its four texels' (colour
/// times alpha, and alpha), so a soft edge fades into the surface's own colour with distance
/// rather than into the colour of the texels it leaves bare.
fn premultiplied_texture(name: &'static str, size: u32, linear: Vec<[f32; 4]>) -> TextureData {
    let mut current: Vec<[f32; 4]> = linear
        .into_iter()
        .map(|[r, g, b, a]| [r * a, g * a, b * a, a])
        .collect();
    let encode = |level: &[[f32; 4]]| {
        encode(level, |c| {
            [
                to_byte(linear_to_srgb(c[0])),
                to_byte(linear_to_srgb(c[1])),
                to_byte(linear_to_srgb(c[2])),
                to_byte(c[3]),
            ]
        })
    };
    let mut levels = vec![encode(&current)];
    let mut side = size;
    while side > 1 {
        current = downsample(&current, side, |a, b, c, d| {
            [0, 1, 2, 3].map(|k| (a[k] + b[k] + c[k] + d[k]) * 0.25)
        });
        side /= 2;
        levels.push(encode(&current));
    }
    TextureData {
        name: name.into(),
        size,
        height: size,
        srgb: true,
        levels,
    }
}

/// Grime at the foot of a wall (D-074): rain splashed up with soil, densest at the ground
/// (`v` = 1) and gone by the top (`v` = 0), its upper edge wandering and speckled where the
/// splashes thin out; it repeats along `u`, for a strip 2 m a repeat and 1.1 m high whose foot
/// stands 0.1 m under the ground.
pub fn decal_grime(seed: u64, size: u32) -> TextureData {
    kept("texture-decal-grime", &(seed, size), || {
        let texels = grid(size, |u, v| {
            // Metres over the ground, and the band's top along the wall.
            let h = 1.0 - 1.1 * v;
            let edge = 0.28 + 0.34 * fbm(seed, u, 0.37, 3, 3);
            let band = 1.0 - smoothstep(edge - 0.32, edge + 0.05, h);
            let foot = 1.0 - smoothstep(0.0, 0.22, h);
            let mottle = fbm(seed ^ 0x6A1, u, v, 8, 4);
            let speck = smoothstep(0.62, 0.78, fbm(seed ^ 0x5EC, u, v, 48, 2))
                * (1.0 - smoothstep(edge, edge + 0.22, h))
                * smoothstep(edge - 0.2, edge, h);
            let alpha =
                ((0.58 * band + 0.3 * foot) * (0.55 + 0.45 * mottle) + 0.3 * speck).clamp(0.0, 0.9);
            // Brown soil, greener and darker at the very foot where it stays damp.
            let soil = [0.19, 0.16, 0.12];
            let damp = [0.11, 0.12, 0.09];
            let c: [f32; 3] = std::array::from_fn(|k| soil[k] + (damp[k] - soil[k]) * foot);
            [c[0], c[1], c[2], alpha]
        });
        premultiplied_texture("decal grime", size, texels)
    })
}

/// Wear on a paving (D-074): a faint, warm smudge of dirt broken into irregular patches and
/// streaks along `u` (where feet and water carried it), mottled finely, none of it round; a stamp
/// clamped at its edges, gone before them. Round, dark, even patches read as shadows (the owner,
/// 2026-10-19).
pub fn decal_stain(seed: u64, size: u32) -> TextureData {
    kept("texture-decal-stain", &(seed, size), || {
        let texels = grid(size, |u, v| {
            // An ellipse twice as long along u as across, 0 in the middle, 1 at its rim.
            let r = ((u - 0.5).powi(2) + (2.0 * (v - 0.5)).powi(2)).sqrt() * 2.0;
            // Patches: broad noise over a threshold that falls towards the rim, so the smudge
            // breaks into islands with streaks along u rather than one blob.
            let broad = fbm(seed, u, v * 0.5, 4, 4);
            let streaks = fbm(seed ^ 0x37C, u * 0.25, v, 16, 2);
            let patches = smoothstep(0.5, 0.7, 0.55 * broad + 0.25 * streaks + 0.45 * (1.0 - r));
            let fine = fbm(seed ^ 0x57A, u, v, 32, 3);
            let alpha =
                (patches * (0.08 + 0.14 * fine) * (1.0 - smoothstep(0.8, 1.0, r))).clamp(0.0, 0.25);
            [0.17, 0.125, 0.08, alpha]
        });
        premultiplied_texture("decal stain", size, texels)
    })
}

/// Cracks in a paving or a render (D-074): a few dark lines along the edges of a Voronoi tiling,
/// thinning and fading out towards the stamp's rim; a stamp clamped at its edges.
pub fn decal_cracks(seed: u64, size: u32) -> TextureData {
    kept("texture-decal-cracks", &(seed, size), || {
        const CELLS: i32 = 5;
        let point = |i: i32, j: i32| {
            let h = |s: u64| unit_f32(hash_cell2(seed ^ s, i, j));
            [
                i as f32 + 0.15 + 0.7 * h(0x51),
                j as f32 + 0.15 + 0.7 * h(0x52),
            ]
        };
        let texels = grid(size, |u, v| {
            let (x, y) = (u * CELLS as f32, v * CELLS as f32);
            let (ci, cj) = (x.floor() as i32, y.floor() as i32);
            // The nearest two points: a crack where they are equally near.
            let (mut d1, mut d2) = (f32::MAX, f32::MAX);
            for j in cj - 1..=cj + 1 {
                for i in ci - 1..=ci + 1 {
                    let p = point(i, j);
                    let d = ((p[0] - x).powi(2) + (p[1] - y).powi(2)).sqrt();
                    if d < d1 {
                        d2 = d1;
                        d1 = d;
                    } else if d < d2 {
                        d2 = d;
                    }
                }
            }
            let rim = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 2.0;
            let width = 0.06 * (1.0 - rim).max(0.0);
            let line = 1.0 - smoothstep(width * 0.3, width, d2 - d1);
            let wander = fbm(seed ^ 0xC4A, u, v, 8, 3);
            let alpha = (line * smoothstep(0.35, 0.65, wander + 0.3 * (1.0 - rim))).clamp(0.0, 1.0);
            [0.05, 0.045, 0.04, alpha * 0.9]
        });
        premultiplied_texture("decal cracks", size, texels)
    })
}

/// A stretch of wall round a balcony and the shade its railing lays on it ([`railing_shade`]).
#[derive(Clone, Debug)]
pub struct RailingShade {
    /// The shade, linear: its red the share of the ambient light the wall keeps under the
    /// railing (1: all of it), `u` along the wall and `v` down it; white along its edges.
    pub texture: TextureData,
    /// The stretch's middle in the module's frame: along the wall from the opening's first jamb,
    /// and up from the balcony's floor, metres.
    pub centre: [f32; 2],
    /// Its half width and its half height, metres.
    pub half: [f32; 2],
}

/// How far out of its wall a module's metal or stone must reach to shade it as a thing standing
/// free before it, metres: a railing does, a shutter's hinges flat on its leaf do not.
const SHADE_FREE: f32 = 0.1;
/// The wall a railing's shade is kept over, past the railing's ends, under the balcony's floor
/// and over its top rail, metres: where it has faded to a few hundredths.
const SHADE_PAST: [f32; 3] = [0.5, 0.6, 0.8];
/// The directions a point of the wall looks along, a side of their stratified square.
const SHADE_RAYS: u32 = 24;

/// The shade a balcony's railing lays on the wall behind it (D-117's second step, #442; the
/// occlusion an object casts kept round it, Kontkanen and Laine 2005, Malmer et al. 2007), for
/// the kit's balcony before an opening `w` by `h` metres with a reveal of `reveal`
/// (`forge_geom::modules`). At each point of the wall, the cosine-weighted share of the
/// directions out of it that the slab and the railing leave open, over the share the slab alone
/// leaves: the railing's own part, since the screen's occlusion keeps the slab's and leaves thin
/// metal out (`RenderLayer::thin_occluder`). No falloff with distance: a bar hides what is behind
/// it wherever it stands. It fades to none over the outer eighth of its stretch, so the decal
/// that lays it (`DecalAlpha::Shade`) shows no edge. `None` for a module without a railing.
/// `size`: the texture's side, a power of two.
pub fn railing_shade(w: f32, h: f32, reveal: f32, size: u32) -> Option<RailingShade> {
    use forge_geom::modules::{self, METAL, STONE};
    use glam::Vec3;
    assert!(size.is_power_of_two(), "{size}");
    let mesh = modules::module_with("balcony", w, h, reveal, false)?;
    let railing: Vec<[Vec3; 2]> = modules::section_boxes(&mesh, METAL)
        .into_iter()
        .filter(|q| q[1].z > SHADE_FREE)
        .collect();
    if railing.is_empty() {
        return None;
    }
    // The slab and its consoles: the stone under the balcony's floor.
    let slab: Vec<[Vec3; 2]> = modules::section_boxes(&mesh, STONE)
        .into_iter()
        .filter(|q| q[1].z > SHADE_FREE && q[1].y <= 1e-3)
        .collect();
    let (lo, hi) = railing.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), q| {
        (a.min(q[0]), b.max(q[1]))
    });
    let (x0, x1) = (lo.x - SHADE_PAST[0], hi.x + SHADE_PAST[0]);
    let (y0, y1) = (-SHADE_PAST[1], hi.y + SHADE_PAST[2]);
    let inputs = (
        format!("{railing:?}{slab:?}"),
        size,
        SHADE_RAYS,
        SHADE_PAST.map(f32::to_bits),
    );
    let texture = kept("texture-railing-shade", &inputs, || {
        // Whether a ray from `p` along `d` meets one of `boxes`.
        let meets = |boxes: &[[Vec3; 2]], p: Vec3, d: Vec3| {
            boxes.iter().any(|b| {
                let (mut near, mut far) = (1e-4f32, f32::MAX);
                for i in 0..3 {
                    if d[i].abs() < 1e-9 {
                        if p[i] < b[0][i] || p[i] > b[1][i] {
                            return false;
                        }
                        continue;
                    }
                    let (s, t) = ((b[0][i] - p[i]) / d[i], (b[1][i] - p[i]) / d[i]);
                    near = near.max(s.min(t));
                    far = far.min(s.max(t));
                }
                near <= far
            })
        };
        // Cosine-weighted directions about the wall's normal, +z, the same at every point: what
        // differs from a texel to the next is the railing, not the sampling.
        let directions: Vec<Vec3> = (0..SHADE_RAYS * SHADE_RAYS)
            .map(|k| {
                let u = ((k % SHADE_RAYS) as f32 + 0.5) / SHADE_RAYS as f32;
                let v = ((k / SHADE_RAYS) as f32 + 0.5) / SHADE_RAYS as f32;
                let (r, turn) = (u.sqrt(), std::f32::consts::TAU * v);
                Vec3::new(r * turn.cos(), r * turn.sin(), (1.0 - u).sqrt())
            })
            .collect();
        let kept_share = grid(size, |u, v| {
            let p = Vec3::new(x0 + u * (x1 - x0), y1 - v * (y1 - y0), 1e-3);
            let (mut past_slab, mut past_both) = (0u32, 0u32);
            for &d in &directions {
                if !meets(&slab, p, d) {
                    past_slab += 1;
                    past_both += u32::from(!meets(&railing, p, d));
                }
            }
            // A point the slab covers takes no shade from the railing.
            let share = if past_slab == 0 {
                1.0
            } else {
                past_both as f32 / past_slab as f32
            };
            let edge = u.min(1.0 - u).min(v).min(1.0 - v);
            1.0 - (1.0 - share) * smoothstep(0.0, 0.125, edge)
        });
        let mut levels = Vec::new();
        let (mut level, mut side) = (kept_share, size as usize);
        loop {
            levels.push(encode(&level, |&s| {
                let b = to_byte(s);
                [b, b, b, 255]
            }));
            if side == 1 {
                break;
            }
            let half = side / 2;
            level = (0..half * half)
                .map(|k| {
                    let (x, y) = (2 * (k % half), 2 * (k / half));
                    0.25 * (level[y * side + x]
                        + level[y * side + x + 1]
                        + level[(y + 1) * side + x]
                        + level[(y + 1) * side + x + 1])
                })
                .collect();
            side = half;
        }
        TextureData {
            name: "railing shade".into(),
            size,
            height: size,
            srgb: false,
            levels,
        }
    });
    Some(RailingShade {
        texture,
        centre: [(x0 + x1) * 0.5, (y0 + y1) * 0.5],
        half: [(x1 - x0) * 0.5, (y1 - y0) * 0.5],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_railing_shades_the_wall_between_its_rails_and_none_at_its_stretch_s_edges() {
        // The kit's balcony before an opening of 1.2 m: railed from -0.69 to 1.89 m, 1 m tall.
        let shade = railing_shade(1.2, 2.5, 0.22, 64).expect("a balcony has a railing");
        assert!((shade.centre[0] - 0.6).abs() < 1e-4 && (shade.centre[1] - 0.6).abs() < 1e-4);
        assert!((shade.half[0] - 1.79).abs() < 1e-4 && (shade.half[1] - 1.2).abs() < 1e-4);
        assert_eq!(shade.texture.levels.len(), 7);
        let at = |x: f32, y: f32| {
            let u = (x - (shade.centre[0] - shade.half[0])) / (2.0 * shade.half[0]);
            let v = ((shade.centre[1] + shade.half[1]) - y) / (2.0 * shade.half[1]);
            let (i, j) = ((u * 64.0) as usize, (v * 64.0) as usize);
            f32::from(shade.texture.levels[0][(j * 64 + i) * 4]) / 255.0
        };
        // Half way up the railing, in the middle of the opening and beside it: a fifth to a
        // half of the light taken.
        for x in [0.6, -0.35, 1.55] {
            let s = at(x, 0.5);
            assert!((0.5..0.85).contains(&s), "{x}: {s}");
        }
        // The same on both sides of the opening's middle.
        assert!((at(-0.35, 0.5) - at(1.55, 0.5)).abs() < 0.02);
        // Less over the top rail than between the rails, and none at the stretch's edges.
        assert!(
            at(0.6, 1.4) > at(0.6, 0.5) + 0.1,
            "{} {}",
            at(0.6, 1.4),
            at(0.6, 0.5)
        );
        let texels = &shade.texture.levels[0];
        for k in 0..64 {
            for (i, j) in [(k, 0), (k, 63), (0, k), (63, k)] {
                assert!(texels[(j * 64 + i) * 4] >= 253, "{i} {j}");
            }
        }
        // Every texel a share, its last level their mean.
        let mean = texels.chunks(4).map(|t| f32::from(t[0])).sum::<f32>() / (64.0 * 64.0);
        assert!(
            (f32::from(shade.texture.levels[6][0]) - mean).abs() < 2.0,
            "{mean}"
        );
    }

    #[test]
    fn kept_textures_read_back_byte_for_byte() {
        let dir = std::env::temp_dir().join(format!("forge-kept-textures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = DerivedCache::new(&dir);
        let key = KeyHasher::new().debug(&(5, 64)).key(1);
        let made = cache.get_or_make("texture-facade", key, || facade(5, 64, 0.4));
        let read = cache.get_or_make("texture-facade", key, || facade(5, 64, 0.4));
        assert!(!made.from_cache && read.from_cache);
        for (a, b) in made.value.iter().zip(&read.value) {
            assert_eq!(
                (&a.name, a.size, a.height, a.srgb),
                (&b.name, b.size, b.height, b.srgb)
            );
            assert_eq!(a.levels, b.levels);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn noise_repeats_at_its_period() {
        for (x, y) in [(0.3_f32, 0.7_f32), (2.5, 3.25), (7.9, 0.1)] {
            let a = periodic_noise(7, x, y, 8);
            // The shifted coordinate rounds differently in its last bits.
            assert!((a - periodic_noise(7, x + 8.0, y, 8)).abs() < 1e-5);
            assert!((a - periodic_noise(7, x, y - 8.0, 8)).abs() < 1e-5);
        }
        // And fbm over the texture: u = 0 and u = 1 meet.
        let near_edge = fbm(3, 0.999_99, 0.4, 4, 5);
        let wrapped = fbm(3, -0.000_01, 0.4, 4, 5);
        assert!((near_edge - wrapped).abs() < 1e-4);
        // So do the cells of the stones, the fragments and the shrubs.
        let (a, b) = (worley(3, 0.999_99, 0.4, 14), worley(3, -0.000_01, 0.4, 14));
        assert!((a.0 - b.0).abs() < 1e-3 && a.2 == b.2);
    }

    #[test]
    fn every_texture_has_its_full_mip_chain() {
        for texture in rock(1, 64)
            .into_iter()
            .chain(concrete(1, 64))
            .chain(brick(1, 64))
            .chain(grass(1, 64))
            .chain(gravel(1, 64))
            .chain(scree(1, 64))
            .chain(scrub(1, 64))
            .chain([mip_ramp(64)])
        {
            assert_eq!(texture.levels.len(), 7, "{}", texture.name);
            for (k, level) in texture.levels.iter().enumerate() {
                let side = 64 >> k;
                assert_eq!(level.len(), side * side * 4, "{} level {k}", texture.name);
            }
        }
    }

    /// Each quarter of the leaf atlas is a spray covering a third to two thirds of it, nothing
    /// on its edges (the cards' margins), and an alpha test at a half keeps the same share of
    /// it at every mip down to 4 × 4 texels a quarter. `FORGE_LEAVES_PNG=path` writes level 0.
    #[test]
    fn the_leaf_atlas_s_sprays_cover_their_quarters_and_keep_it_in_the_mips() {
        let size = 256;
        let atlas = leaves(3, size);
        assert_eq!(atlas.levels.len(), 9);
        if let Ok(path) = std::env::var("FORGE_LEAVES_PNG") {
            image::save_buffer(&path, &atlas.levels[0], size, size, image::ColorType::Rgba8)
                .expect("written");
        }
        let alpha = |level: usize, x: u32, y: u32| {
            let side = size >> level;
            f32::from(atlas.levels[level][((y * side + x) * 4 + 3) as usize]) / 255.0
        };
        let half = size / 2;
        for spray in LeafSpray::ALL {
            let q = spray.quarter();
            let (x0, y0) = ((q % 2) * half, (q / 2) * half);
            let mut cover = 0.0;
            for y in y0..y0 + half {
                for x in x0..x0 + half {
                    cover += alpha(0, x, y);
                }
            }
            cover /= (half * half) as f32;
            assert!((0.3..0.7).contains(&cover), "{spray:?}: {cover:.2}");
            for k in 0..half {
                for (x, y) in [(x0 + k, y0), (x0, y0 + k), (x0 + k, y0 + half - 1)] {
                    assert_eq!(alpha(0, x, y), 0.0, "{spray:?} at {x}, {y}");
                }
            }
            // The share the test keeps at each level, against level 0's.
            let kept = |level: usize| {
                let quarter = half >> level;
                let mut n = 0;
                for y in 0..quarter {
                    for x in 0..quarter {
                        if alpha(level, (x0 >> level) + x, (y0 >> level) + y) >= 0.5 {
                            n += 1;
                        }
                    }
                }
                n as f32 / (quarter * quarter) as f32
            };
            let base = kept(0);
            for level in 1..=5 {
                let share = kept(level);
                // A quarter of 4 × 4 texels keeps whole sixteenths.
                assert!(
                    (share - base).abs() <= 0.04_f32.max(1.0 / (half >> level).pow(2) as f32),
                    "{spray:?} at level {level}: {share:.3} of it kept, {base:.3} at level 0"
                );
            }
        }
    }

    /// Each cell of the shoots' atlas holds a shoot, nothing on its edges, and an alpha test at a
    /// half keeps the same share of it at every mip down to 8 × 8 texels a cell, as the leaf
    /// atlas's quarters. Each shoot's leaf length and cover, which size the shoots' cards and
    /// their count (`forge_geom::flora::shoots`), are its [`LeafSpray::shoots`] on the village's
    /// atlas (seed 41, 2048 texels); else the message gives the table as measured.
    /// `FORGE_SHOOTS_PNG=path` writes its level 0.
    #[test]
    fn the_shoots_atlas_s_cells_hold_their_shoots_at_their_size_and_cover() {
        let size = 2048_u32;
        let atlas = shoot_leaves(41, size);
        assert_eq!(atlas.levels.len(), 12);
        if let Ok(path) = std::env::var("FORGE_SHOOTS_PNG") {
            image::save_buffer(&path, &atlas.levels[0], size, size, image::ColorType::Rgba8)
                .expect("written");
        }
        let alpha = |level: usize, x: u32, y: u32| {
            let side = size >> level;
            f32::from(atlas.levels[level][((y * side + x) * 4 + 3) as usize]) / 255.0
        };
        let cell = size / SHOOT_VARIANTS;
        let (mut table, mut wrong) = (String::new(), false);
        for spray in LeafSpray::ALL {
            table += &format!("            Self::{spray:?} => [\n");
            for variant in 0..SHOOT_VARIANTS {
                let (x0, y0) = (variant * cell, spray.quarter() * cell);
                for k in 0..cell {
                    for (x, y) in [
                        (x0 + k, y0),
                        (x0, y0 + k),
                        (x0 + cell - 1, y0 + k),
                        (x0 + k, y0 + cell - 1),
                    ] {
                        assert_eq!(alpha(0, x, y), 0.0, "{spray:?} {variant} at {x}, {y}");
                    }
                }
                let kept = |level: usize| {
                    let side = cell >> level;
                    let mut n = 0;
                    for y in 0..side {
                        for x in 0..side {
                            n += u32::from(
                                alpha(level, (x0 >> level) + x, (y0 >> level) + y) >= 0.5,
                            );
                        }
                    }
                    n as f32 / (side * side) as f32
                };
                let base = kept(0);
                for level in 1..=6 {
                    let share = kept(level);
                    assert!(
                        (share - base).abs() <= 0.04_f32.max(1.0 / (cell >> level).pow(2) as f32),
                        "{spray:?} {variant} at level {level}: {share:.3} kept, {base:.3} at 0"
                    );
                }
                // The card's own share, inside its texture coordinates.
                let ([u0, v0], [u1, v1]) = spray.shoot_uv_box(variant);
                let (x0, x1) = ((u0 * size as f32) as u32, (u1 * size as f32) as u32);
                let (y0, y1) = ((v0 * size as f32) as u32, (v1 * size as f32) as u32);
                let mut n = 0;
                for y in y0..y1 {
                    for x in x0..x1 {
                        n += u32::from(alpha(0, x, y) >= 0.5);
                    }
                }
                let cover = n as f32 / ((x1 - x0) * (y1 - y0)) as f32;
                let leaf = shoot_strokes(41, spray, variant).1;
                let (kept_leaf, kept_cover) = spray.shoots()[variant as usize];
                wrong |= (leaf - kept_leaf).abs() > 0.002 || (cover - kept_cover).abs() > 0.005;
                table += &format!("                ({leaf:.3}, {cover:.3}),\n");
            }
            table += "            ],\n";
        }
        assert!(!wrong, "`LeafSpray::shoots` is now:\n{table}");
    }

    #[test]
    fn normals_are_unit_and_face_out() {
        let [_, normal] = rock(5, 32);
        for texel in normal.levels[0].chunks(4) {
            let n = [0, 1, 2].map(|k| texel[k] as f32 / 255.0 * 2.0 - 1.0);
            let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((length - 1.0).abs() < 0.02, "length {length}");
            assert!(n[2] > 0.0);
        }
    }

    #[test]
    fn albedo_mips_keep_the_mean_in_linear_light() {
        let [albedo, _] = brick(9, 64);
        let mean = |level: &[u8]| {
            level
                .chunks(4)
                .map(|t| srgb_to_linear(t[0] as f32 / 255.0))
                .sum::<f32>()
                / (level.len() / 4) as f32
        };
        let top = mean(&albedo.levels[0]);
        let last = mean(albedo.levels.last().unwrap());
        assert!((top - last).abs() < 0.01, "{top} vs {last}");
    }

    /// `width × height` RGBA texels from `f(x, y)`, encoded as a PNG.
    fn png(width: u32, height: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let image = image::RgbaImage::from_fn(width, height, |x, y| image::Rgba(f(x, y)));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    /// A model's image of any size: resampled to powers of two, every level down to 1 × 1 on
    /// both sides, a colour's mean kept in linear light, normals unit.
    #[test]
    fn a_model_s_image_gets_its_whole_chain() {
        // 100 × 30: 128 × 32, eight levels (the last 1 × 1).
        let checker = png(100, 30, |x, y| {
            let v = if (x / 5 + y / 5) % 2 == 0 { 255 } else { 0 };
            [v, v, v, 255]
        });
        let color = decode_image("checker", &checker, ImageUse::Color).unwrap();
        assert_eq!((color.size, color.height), (128, 32));
        assert!(color.srgb);
        assert_eq!(color.levels.len(), 8);
        for (k, level) in color.levels.iter().enumerate() {
            let (w, h) = ((128 >> k).max(1), (32 >> k).max(1));
            assert_eq!(level.len(), w * h * 4, "level {k}");
        }
        // Black and white in equal parts: half the light, so about 188 in sRGB, not 128.
        let last = color.levels.last().unwrap()[0];
        assert!((180..=196).contains(&last), "{last}");
        let data = decode_image("checker", &checker, ImageUse::Data).unwrap();
        assert!(!data.srgb);
        let last = data.levels.last().unwrap()[0];
        assert!((120..=136).contains(&last), "{last}");
        // Normals tilting 45° either way average to straight up, shortened to cos 45° (their
        // variance, for Toksvig's factor, #331); a flat map's mips stay unit.
        let bumps = png(8, 8, |x, _| {
            if x % 2 == 0 {
                [218, 128, 218, 255]
            } else {
                [38, 128, 218, 255]
            }
        });
        let normal = decode_image("bumps", &bumps, ImageUse::Normal).unwrap();
        let n = &normal.levels.last().unwrap()[..3];
        assert!(
            (n[0] as i32 - 128).abs() <= 1 && (n[2] as i32 - 218).abs() <= 2,
            "{n:?}"
        );
        let flat = png(8, 8, |_, _| [128, 128, 255, 255]);
        let flat = decode_image("flat", &flat, ImageUse::Normal).unwrap();
        let n = &flat.levels.last().unwrap()[..3];
        assert!(n[2] >= 254, "{n:?}");
        // The same pixels made in memory (a game's bake at load) give the same levels.
        let raw: Vec<u8> = (0..64)
            .flat_map(|i| {
                if (i % 8) % 2 == 0 {
                    [218, 128, 218, 255]
                } else {
                    [38, 128, 218, 255]
                }
            })
            .collect();
        let made = texture_from_rgba8("bumps", &raw, 8, 8, ImageUse::Normal);
        assert_eq!(made.levels, normal.levels);
        assert!(decode_image("garbage", b"not an image", ImageUse::Color).is_err());
    }

    #[test]
    fn the_ramp_holds_its_level_in_every_level() {
        let ramp = mip_ramp(16);
        for (k, level) in ramp.levels.iter().enumerate() {
            assert_eq!(level[0], to_byte(k as f32 / 16.0));
        }
    }
}
