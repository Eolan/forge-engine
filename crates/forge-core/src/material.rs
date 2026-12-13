//! The material record (D-007): one row per material that every system reads, so that ice
//! looks like ice, slips like ice and sounds like ice from the same entry.
//!
//! A row has a render layer (the shading class, colours, surface, textures), a physics layer
//! (density, friction, restitution), a sound layer (the surface its footsteps and impacts are
//! made for) and gameplay tags. The renderer uploads the render layers as a table the
//! visibility resolve indexes by each instance's material id (`forge_render::material`);
//! physics and audio read the same rows.
//! Weather overrides and the deformable layer join the row with the systems that use them.

use std::fmt;

/// Index of a row in a [`MaterialTable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaterialId(pub u32);

/// Index of a texture in the renderer's texture set (`forge_render::material::TextureSet`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureId(pub u32);

/// How a surface is shaded: each class is its own shading pass over the pixels that show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShadingClass {
    /// Opaque, lit by the sun with a soft highlight; optional textures.
    #[default]
    Standard,
    /// Ice: colour from how the surface faces its object's centre, a sharp highlight and
    /// light scattered back where the surface turns away from the sun.
    Ice,
    /// Ground in layers (issue #42): the row's albedo texture is a layer map, one layer id per
    /// texel (`R8_UINT`, `TextureSet::add_layer_map`), laid over `texture_scale` metres of
    /// the object's x and z around its origin. Layer `k` is shaded as the standard row `k + 1`
    /// after this one, and neighbouring layers blend across a texel.
    Layered,
    /// Jelly (#180): a clear body seen through, bent and tinted by it (`color_a` is what 0.3 m
    /// of it lets through), a little cloudy (its `bubbles` scatter as the ice's, in the colour
    /// `color_b`), with the sun glowing through it. With ray queries under a sky; else its
    /// cloud's colour.
    Jelly,
}

impl ShadingClass {
    /// Every class, in the order of their indices.
    pub const ALL: [ShadingClass; 4] = [
        ShadingClass::Standard,
        ShadingClass::Ice,
        ShadingClass::Layered,
        ShadingClass::Jelly,
    ];

    /// The index the GPU tables use (`MATERIAL_CLASS_*` in `meshlet.slang`).
    pub fn index(self) -> u32 {
        match self {
            ShadingClass::Standard => 0,
            ShadingClass::Ice => 1,
            ShadingClass::Layered => 2,
            ShadingClass::Jelly => 3,
        }
    }

    /// Lower-case name, as the profiler shows it (`shading/<name>`).
    pub fn name(self) -> &'static str {
        match self {
            ShadingClass::Standard => "standard",
            ShadingClass::Ice => "ice",
            ShadingClass::Layered => "layered",
            ShadingClass::Jelly => "jelly",
        }
    }
}

/// How a texture repeats past 0–1 along one axis (glTF's wrapping modes, D-047).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Wrap {
    /// Tiles.
    #[default]
    Repeat,
    /// Holds the edge texel.
    Clamp,
    /// Tiles, every other repeat mirrored.
    Mirror,
}

impl Wrap {
    /// Its index in the GPU's table of wrapping samplers (`SAMPLER_ANISOTROPIC_WRAP` in
    /// `bindless.slang`: the sampler for `(u, v)` is `3 u + v` after it).
    pub fn index(self) -> u32 {
        match self {
            Wrap::Repeat => 0,
            Wrap::Clamp => 1,
            Wrap::Mirror => 2,
        }
    }
}

/// A standard row whose textures are read by the mesh's texture coordinates (D-047) instead of
/// projected along the object's axes: a model's material as glTF's metallic-roughness model
/// gives it. The row's `albedo_texture` is the base colour map (times `color_a`), its
/// `normal_texture` the tangent-space normal map (its x and y times `normal_strength`), its
/// `roughness` the roughness factor; a mesh without UVs draws the row's factors alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvMapping {
    /// The UV transform (`KHR_texture_transform`): `u' = t[0] u + t[1] v + t[2]`,
    /// `v' = t[3] u + t[4] v + t[5]`.
    pub transform: [f32; 6],
    /// How the textures repeat along u and v.
    pub wrap: [Wrap; 2],
    /// Metalness, 0 for a dielectric to 1 for a metal. A metal keeps no diffuse colour,
    /// reflects as much as its base colour's brightest channel at normal incidence, and its
    /// highlight weighs [`metal_highlight`] in place of the row's `specular`.
    pub metallic: f32,
    /// Roughness in its green channel and metalness in its blue, multiplying the row's
    /// `roughness` and `metallic`.
    pub metallic_roughness_texture: Option<TextureId>,
    /// Ambient occlusion in its red channel: it darkens the sky's and the probes' light, not
    /// the sun's.
    pub occlusion_texture: Option<TextureId>,
    /// How much of the occlusion applies: `1 + strength × (occlusion − 1)`.
    pub occlusion_strength: f32,
    /// The emitted colour, multiplying the row's `emissive`.
    pub emissive_texture: Option<TextureId>,
    /// Where the surface is cut out: pixels whose base colour alpha (`alpha` times the base
    /// colour map's) falls under it are not drawn, and rays pass them (glTF's `MASK`, #171).
    pub alpha_cutoff: Option<f32>,
    /// With `alpha_cutoff`: the cut-out grows fuller as it draws smaller (D-116). In the camera's
    /// raster its alpha is scaled up with the mip level its map is read at, so leaves a few
    /// pixels across close the gaps between them, which an upscaler's jitter turned into
    /// shimmer; drawn large it is as its map cuts it. The rays and the shadows' own raster meet
    /// it as cut.
    pub fuller_far: bool,
    /// The base colour factor's alpha. A layered material's layer ([`Multilayer`]): its opacity,
    /// the share of its mask it covers.
    pub alpha: f32,
    /// A layered material's layer (D-095): its roughness and metalness each from its own
    /// single-channel map (`metallic_roughness_texture`'s red, `metalness_texture`'s red),
    /// remapped from 0–1 to these ranges: roughness `[0]` to `[1]`, metalness `[2]` to `[3]`
    /// (without a map, the range's start). Its `occlusion_texture` is then unused.
    pub levels: Option<[f32; 4]>,
    /// With `levels`: the metalness map (red).
    pub metalness_texture: Option<TextureId>,
    /// A layered material's layer (D-095): its microblend, which breaks up the edge of its mask.
    pub microblend: Option<Microblend>,
}

/// A layered material's layer's microblend (D-095's next step): a tiling detail texture whose
/// alpha `a` breaks up the edge of the layer's mask `m` at its `contrast` `c` (clamped to
/// 0.00001–1), the layer's weight then `saturate(((a + m − 1)(1 − c) + m c) / c)` times its
/// opacity. At contrast 1 the mask is as it is; lower, the mask's soft rise becomes a ragged edge
/// where the microblend's alpha crosses it (scratches, leaks, filth). The form is the shipped
/// game's, as WolvenKit's Blender add-on reconstructs it from its shader graph. The microblend's
/// normal (red and green, at `normal_strength`, negative inverting it) bends the layer's where
/// the mask is broken (under 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Microblend {
    /// Its texture (alpha the breakup; linear).
    pub texture: TextureId,
    /// How many times it repeats over the mesh's UVs.
    pub tiles: f32,
    /// How sharply the mask's edge follows its alpha (1: not at all).
    pub contrast: f32,
    /// Its normal's strength (negative: the bumps inverted).
    pub normal_strength: f32,
    /// Its offset over the UVs, after the tiling.
    pub offset: [f32; 2],
}

/// A layered material (D-095, an authored city's surfaces): its layers are `layers` rows from
/// `offset` rows after its own (a mesh's block lists its sections' rows first, their layers after
/// them), UV-mapped standard rows (each its template's tiled maps, tint and levels,
/// [`UvMapping::levels`]), laid front to back, each over those under it by its mask times its
/// opacity ([`UvMapping::alpha`]). Layer 0 covers all; layer `k`'s mask is channel
/// `(k - 1) % 4` of `masks[(k - 1) / 4]` (RGBA8, filtered, at the mesh's UVs), or with
/// [`Multilayer::pairs`] channel `(k - 1) % 2` of `masks[(k - 1) / 2]` (BC5). `presence`
/// (`R32_UINT`, its levels the union of those under them) has a bit per layer present in each
/// 8 × 8 block of mask texels or round it: the resolve weighs those alone. Rays and far views take
/// the row's own colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Multilayer {
    /// Its layers (at most 32).
    pub layers: u32,
    /// Its first layer's row, this many rows after its own (1: the next row).
    pub offset: u32,
    /// Its masks' textures, four layers' a texture (layers 1 to 4 the first): at most 32 layers,
    /// the last two unused. With [`Self::pairs`], two layers' a texture: at most 21 layers.
    pub masks: [Option<TextureId>; 10],
    /// Its masks two a texture, BC5 (D-105's masks in BC4: a mask in each of its two channels,
    /// half the bytes of four in RGBA8), else four, RGBA8.
    pub pairs: bool,
    /// Its presence map.
    pub presence: TextureId,
}

/// The most a metal's highlight lobe is normalised by ([`metal_highlight`]): Blinn-Phong's
/// (n + 8) / 8 up to the power 56, so that a polished metal's sun glint stays a highlight, not a
/// sparkle the anti-aliasing cannot hold.
pub const METAL_HIGHLIGHT_MAX: f32 = 8.0;

/// A metal's highlight weight ([`UvMapping::metallic`]): its reflectance at normal incidence (its
/// base colour's brightest channel) times the normalisation of a Blinn-Phong lobe of `power`,
/// (n + 8) / 8 (Akenine-Möller et al., *Real-Time Rendering*), up to [`METAL_HIGHLIGHT_MAX`].
/// The weight it replaces, 0.35 over a dielectric's whatever the metal, gave a dark metal
/// chrome's highlight: the Bistro's lamp posts (8.5 %) shone white where Falcor's path-traced
/// reference has them grey (D-084).
pub fn metal_highlight(reflectance: f32, power: f32) -> f32 {
    reflectance * ((power + 8.0) / 8.0).min(METAL_HIGHLIGHT_MAX)
}

impl Default for UvMapping {
    fn default() -> Self {
        Self {
            transform: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            wrap: [Wrap::Repeat; 2],
            metallic: 0.0,
            metallic_roughness_texture: None,
            occlusion_texture: None,
            occlusion_strength: 1.0,
            emissive_texture: None,
            alpha_cutoff: None,
            fuller_far: false,
            alpha: 1.0,
            levels: None,
            metalness_texture: None,
            microblend: None,
        }
    }
}

/// An atlas of pictures of rooms for a window's interior mapping ([`RenderLayer::room_atlas`]): each
/// picture a room seen from its glass, its back wall in the middle and its walls, floor and ceiling
/// narrowing to it, as a kit bakes them. Its rows run from the floor up: a picture's floor lies in
/// its first texels' row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomAtlas {
    /// The atlas, a colour map.
    pub texture: TextureId,
    /// Its rooms across and down, whole numbers of at least 1 (others are rounded up to that).
    pub cells: [f32; 2],
    /// A room's width, height and depth in the mesh's metres, the rooms in rows from its origin
    /// and the glass on its `z` plane, the room towards -z.
    pub room: [f32; 3],
    /// The blinds at its glass; `None`: bare windows.
    pub blinds: Option<RoomBlinds>,
}

/// Blinds at the glass of a window whose rooms are pictures ([`RoomAtlas::blinds`]): they hang
/// from each window's top over a share of its height, each window its own, and take the daylight
/// the window gets where the room behind takes a part of it. By day a facade of such windows
/// reads by its blinds: without them its panes are the rooms' dim pictures, near black beside
/// the sunlit wall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomBlinds {
    /// Their colour, linear.
    pub colour: [f32; 3],
    /// The least and the most of a window's height they cover, 0 to 1: each window takes its
    /// own between the two, by where it stands.
    pub cover: [f32; 2],
    /// How much of the room they hide where they hang, 0 to 1.
    pub opacity: f32,
}

/// What the renderer needs of a material. Colours are linear, in units of the light a white
/// Lambertian surface facing the sun returns (the resolve scales them to luminance).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderLayer {
    /// The shading pass that draws it.
    pub class: ShadingClass,
    /// Base colours. Standard: each instance takes its own mix of the two, from a hash of its
    /// id. Ice: the surface goes from `color_a` in its hollows to `color_b` on its crests.
    pub color_a: [f32; 3],
    /// See `color_a`.
    pub color_b: [f32; 3],
    /// Standard: how much darker the surface gets where it faces its object's centre (0 for
    /// none; meant for rounded objects such as rocks). Layered: how far its layer map's lookup
    /// wanders, in texels, over a noise three texels wide, so the layers' edges do not follow the
    /// map's grid in steps (0: they do, as streets should).
    pub cavity: f32,
    /// Perceptual roughness in [0, 1]: the size of the highlight.
    pub roughness: f32,
    /// Weight of the highlight.
    pub specular: f32,
    /// Light the surface emits, in the units of the colours, or with `emissive_absolute` a
    /// luminance in cd/m².
    pub emissive: [f32; 3],
    /// `emissive` is a luminance in cd/m², converted each frame by the frame's reference
    /// illuminance (D-046): the same light at noon and at midnight, through a running day
    /// (#254). Without it, `emissive` is in the shading's units, relative to that reference.
    pub emissive_absolute: bool,
    /// Ice: light scattered back where the surface turns away from the sun. Leaf cards
    /// (`foliage`), or any other standard row (an authored frond, its normal turned to the viewer
    /// as a two-sided surface's where a card's stays unturned): the share of the sun behind a leaf
    /// that comes through it, per channel of the leaf's colour (#346); 0 none.
    pub scatter: [f32; 3],
    /// Standard: an albedo texture multiplied into the base colour, projected along the
    /// object's three axes (no texture coordinates are needed).
    pub albedo_texture: Option<TextureId>,
    /// Standard: a tangent-space normal map projected the same way.
    pub normal_texture: Option<TextureId>,
    /// Metres of object space one repeat of the textures covers.
    pub texture_scale: f32,
    /// How strongly the normal map bends the normal (1 as authored).
    pub normal_strength: f32,
    /// Standard: hide the textures' repeats (issue #66). Hex-tiling (Mikkelsen 2022) samples
    /// them in overlapping hexagonal tiles, each at a random offset and rotation, blended so
    /// that the contrast holds; the projection is also offset per instance, so objects of one
    /// mesh stop sharing a pattern. For stochastic textures (rock, sand, concrete), never for
    /// structured ones (brick courses, tiles, windows), whose rows it would break.
    pub hex_tiling: bool,
    /// Standard: project the textures, their hex tiles and their brightness noise from the
    /// scene frame instead of the object's, with no offset per instance: continuous across
    /// meshes. For static ground cut into meshes of its own origins (the city's tiles, where a
    /// polygon kept in the next tile's mesh showed as a lighter band, the owner). Never for
    /// movers (their pattern would slide) or rotated instances.
    pub world_projected: bool,
    /// Standard: a window's glass with a room behind it (interior mapping, D-060's step 3): a
    /// ray from the glass into a box in the mesh's own space (a room 4 m wide and 4.5 m deep,
    /// its floor 0.9 m under the glass's foot and its ceiling 2.6 m over it), its walls, floor
    /// and ceiling coloured by the instance, lit by the daylight the window gets or by the row's
    /// `emissive` as a lamp; the glass reflects in front, and `color_b` is a net curtain over
    /// part of the windows. For the kits' windows, whose glass lies on the mesh's `z` plane
    /// with the room towards −z.
    pub interior: bool,
    /// With `interior` (ignored without it): the rooms as pictures of rooms ([`RoomAtlas`]) in place
    /// of the drawn ones: no curtain but the atlas's own blinds ([`RoomBlinds`]), and the row's
    /// `emissive` lights them whole. The rooms stand in
    /// the mesh's own metres, so such a row reads no UVs: its `uv` is ignored.
    pub room_atlas: Option<RoomAtlas>,
    /// With `interior`: align each window's interior box to the quad's per-window UVs (`floor(uv)`
    /// picks the room seed, `frac(uv)` maps `[0, 1]` inside one room cell) so whole-building and
    /// batched-city meshes never slice a partition wall across a window or misalign the floor.
    pub interior_uv: bool,
    /// With `interior`: a shop behind the glass rather than a home: its floor level with the
    /// glass's foot, 6 m deep, shelves of goods on its walls, no curtain, and its lights
    /// brighter than a home's.
    pub shop: bool,
    /// A window's glass that lets the daylight into its room (implied by `interior`): a
    /// probe's ray from a room passes it when it meets its back, as the view from the room does
    /// (D-068). For obscured glass, which shows no room.
    pub glazed: bool,
    /// A lamp's glowing part (D-065): the lamp's light reaches the scene as a lamp
    /// (`forge_render::lamps`), so a probe's ray that meets it takes none of its glow, which
    /// would count the light twice and, met by one ray in hundreds, flicker.
    pub lamp: bool,
    /// A thin thing standing free, a railing's bars or a post (D-117): the ambient occlusion
    /// counts none of its pixels as an occluder (`forge_render::Gtao`), so it does not shade the
    /// wall behind it as a panel would. Its own occlusion is taken from the solid surfaces
    /// round it.
    pub thin_occluder: bool,
    /// Left out of the visibility pass, drawn after the resolve by a pass of its own: the clear
    /// glass over a room whose insides are built (D-065's part 4, `forge_render::Glass`), which
    /// shows the room behind it. The rays still meet the row as it is (a window's `interior`
    /// glass to the probes, as D-068's rooms were tuned).
    pub drawn_after: bool,
    /// Standard: a grating of upright bars drawn on one card, its bars this share of their
    /// spacing wide and as deep (a railing's square bars): the mesh's `u` counts the bars, one a
    /// unit, the first at 1. Drawn double-sided as a cut-out: the share of each pixel the bars
    /// cover, over its footprint and widened by the bars' depth as the view slants along the
    /// card, decides it against the frame's spatio-temporal noise, which TAA averages; the rays
    /// meet the bars themselves. A railing's far form that cannot shimmer (D-013, trim sheets
    /// §2.8): bars thinner than a pixel flickered as geometry.
    pub grating: Option<f32>,
    /// The share of light reflected at normal incidence (Fresnel's F0), rising towards 1 at
    /// grazing angles: 0.04 for most dielectrics (stone, plaster, plastic, uncoated glass),
    /// 0.2–0.4 for coated glass (issue #56).
    pub reflectance: f32,
    /// Ice: the share of its volume held in air bubbles and cracks, which scatter the light
    /// inside it (issue #61). 0 is clear ice, which shows the sun through metres of it in
    /// deep blue; about 0.001 is white ice at the scale of a rock, whose surface turns white
    /// and which lets the light through only at its thin edges. Bubbly ice is lighter too:
    /// its density is `917 (1 − bubbles)` kg/m³.
    pub bubbles: f32,
    /// Layered: a layer whose edge follows a height of the drawn ground instead of the map's
    /// texels (the island's sand, #106).
    pub contour: Option<LayerContour>,
    /// Standard: the textures read by the mesh's texture coordinates, with a model's
    /// metalness, occlusion and emission (D-047); `None` projects them.
    pub uv: Option<UvMapping>,
    /// Seen from both sides (glTF's `doubleSided`, #171): its back faces are drawn, with the
    /// normal turned towards the viewer, and rays meet them as fronts.
    pub double_sided: bool,
    /// Standard with `uv` and its `alpha_cutoff`: leaf cards (D-013). Drawn double-sided, but
    /// their normals are not turned towards the viewer: a crown's normals bend out from its
    /// middle on both sides of a card. Each instance takes its own mix of `color_a` and
    /// `color_b`, as projected rows do. Their map's mips should keep the share of texels the
    /// cut-off keeps (`forge_render::textures::leaves`), or the far crowns thin out. Their
    /// [`Self::scatter`] is the light through a leaf and [`Self::underside`] its underside (#346).
    pub foliage: bool,
    /// Leaf cards (`foliage`, #346): how much paler and greyer a leaf's underside is than its
    /// top, seen from under the crown (0 the same, 1 a holm oak's whitish down).
    pub underside: f32,
    /// [`ShadingClass::Layered`] only: the layers are weighed by the height over the sea, the
    /// slope and the latitude on the frame's planet (#220), not read from a layer map: the
    /// standard rows after this one are the sea, sand, grass, rock and snow.
    pub planet_layers: bool,
    /// Standard with `uv`: a layered material, its layers rows after it ([`Multilayer`], D-095).
    pub multilayer: Option<Multilayer>,
    /// Standard: relief marched in the resolve from a height map ([`Parallax`], D-107).
    pub parallax: Option<Parallax>,
}

/// Relief inside a surface, without geometry (D-107): a standard row's height map, read at the row's
/// own UVs or along its projection (not through hex tiles), marched along the view in the resolve.
/// The mesh is the relief's top: nothing rises out of it, so the silhouette and the depth stay the
/// mesh's. Rays see the mesh alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parallax {
    /// The height map: red 1 high, 0 at the relief's floor (linear).
    pub texture: TextureId,
    /// Metres of the object's space from the relief's top to its floor.
    pub depth: f32,
    /// The map's value that lies on the mesh's surface (over 0): a map that never reaches 1, as a
    /// scan's displacement seldom does, sets where its peaks stand.
    pub top: f32,
    /// How much of the sky's and the probes' light its floor loses, 0 to 1, where the row has no
    /// occlusion map of its own to say so.
    pub cavity: f32,
}

/// A layer of a [`ShadingClass::Layered`] row drawn by the ground's height under each pixel: the
/// rule that made the layer map, at the drawn mesh's resolution. Where the map shows `below`, one
/// of `others` or one of `above`, the pixel takes a layer under `height` (the map's own when it
/// shows `below` or one of `others`, the heaviest of them around it otherwise, `below` where it
/// shows none) and an `above` layer over it (the map's own when it shows one, the heaviest around
/// it otherwise); the other layers keep the map's edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerContour {
    /// The layer under the height where the map shows no other one of them.
    pub below: u8,
    /// The other layers under the height, one bit each (bit `k` for layer `k`): the island's
    /// beaches but its sand (#128).
    pub others: u32,
    /// The layers over the height, one bit each (bit `k` for layer `k`).
    pub above: u32,
    /// Metres of object space.
    pub height: f32,
    /// How far the height wanders over a noise a few metres wide, metres, so the edge does not
    /// run as clean as a contour line.
    pub wander: f32,
}

impl LayerContour {
    /// `below` under `height` and the layers of `above` over it (layers 0 to 31), the height
    /// wandering by `wander` metres.
    pub fn new(below: u8, above: &[u8], height: f32, wander: f32) -> Self {
        assert!(
            above.iter().all(|&layer| layer < 32),
            "layers 0 to 31 over a contour"
        );
        Self {
            below,
            others: 0,
            above: above.iter().fold(0, |mask, &layer| mask | 1 << layer),
            height,
            wander,
        }
    }

    /// The same contour with `others` under the height besides `below` (layers 0 to 31).
    pub fn with_others(mut self, others: &[u8]) -> Self {
        assert!(
            others.iter().all(|&layer| layer < 32),
            "layers 0 to 31 under a contour"
        );
        self.others = others.iter().fold(0, |mask, &layer| mask | 1 << layer);
        self
    }
}

impl Default for RenderLayer {
    fn default() -> Self {
        Self {
            class: ShadingClass::Standard,
            color_a: [0.5; 3],
            color_b: [0.5; 3],
            cavity: 0.0,
            roughness: 0.6,
            specular: 0.05,
            emissive: [0.0; 3],
            emissive_absolute: false,
            scatter: [0.0; 3],
            albedo_texture: None,
            normal_texture: None,
            texture_scale: 1.0,
            normal_strength: 1.0,
            hex_tiling: false,
            world_projected: false,
            interior: false,
            interior_uv: false,
            room_atlas: None,
            shop: false,
            glazed: false,
            lamp: false,
            thin_occluder: false,
            drawn_after: false,
            grating: None,
            reflectance: 0.04,
            bubbles: 0.0,
            contour: None,
            uv: None,
            double_sided: false,
            foliage: false,
            underside: 0.0,
            planet_layers: false,
            multilayer: None,
            parallax: None,
        }
    }
}

impl RenderLayer {
    /// The Blinn-Phong exponent of `roughness` (α = roughness², exponent = 2 / α² − 2),
    /// rounded to a thousandth so that rows written from an exponent give it back exactly. At least a
    /// thousandth: at roughness 1 the exponent is 0, and the shaders' `pow(0, 0)` is NaN.
    pub fn specular_power(&self) -> f32 {
        let alpha = f64::from(self.roughness.clamp(0.02, 1.0)).powi(2);
        let power = 2.0 / (alpha * alpha) - 2.0;
        ((power * 1000.0).round() / 1000.0).max(0.001) as f32
    }

    /// The roughness whose [`RenderLayer::specular_power`] is `power`.
    pub fn roughness_for_power(power: f32) -> f32 {
        (2.0 / (f64::from(power) + 2.0)).sqrt().sqrt() as f32
    }
}

/// What physics will read of a material (`forge-physics`, Phase 3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicsLayer {
    /// kg/m³.
    pub density: f32,
    /// Friction coefficient at rest.
    pub static_friction: f32,
    /// Friction coefficient while sliding.
    pub dynamic_friction: f32,
    /// Share of the normal speed kept by a bounce (0 to 1).
    pub restitution: f32,
}

impl Default for PhysicsLayer {
    fn default() -> Self {
        // Dry rock.
        Self {
            density: 2600.0,
            static_friction: 0.7,
            dynamic_friction: 0.6,
            restitution: 0.2,
        }
    }
}

/// What a foot or a body landing on a material sounds like: the surface `forge-audio`'s foley
/// synthesises (D-011's modal banks per material).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SoundSurface {
    /// Stone, brick, concrete, rock: rings briefly and high.
    #[default]
    Stone,
    /// Loose gravel: grains ticking.
    Gravel,
    /// Grass over soil, and other soft ground: a dull press and a rustle.
    Grass,
    /// Boards, crates, logs.
    Wood,
    /// Plates, grates, barrels.
    Metal,
    /// Shallow water.
    Water,
}

/// What audio reads of a material (D-007's audio layer).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SoundLayer {
    /// Its footsteps and impacts; `None` for a material with no ring of its own (rubber, cloth,
    /// flesh): only what it strikes rings.
    pub surface: Option<SoundSurface>,
}

impl Default for SoundLayer {
    fn default() -> Self {
        // Rock's, as the physics layer's default.
        Self {
            surface: Some(SoundSurface::Stone),
        }
    }
}

/// Gameplay tags of a material, as bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MaterialTags(pub u32);

impl MaterialTags {
    /// Low friction for characters and wheels.
    pub const SLIPPERY: MaterialTags = MaterialTags(1);
    /// Takes footprints and tracks (snow, sand, mud).
    pub const DEFORMABLE: MaterialTags = MaterialTags(2);
    /// Burns.
    pub const FLAMMABLE: MaterialTags = MaterialTags(4);
    /// Can be climbed.
    pub const CLIMBABLE: MaterialTags = MaterialTags(8);
    /// Floats.
    pub const BUOYANT: MaterialTags = MaterialTags(16);
    /// Characters sink into it.
    pub const SINKABLE: MaterialTags = MaterialTags(32);

    /// Whether every bit of `other` is set.
    pub fn contains(self, other: MaterialTags) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for MaterialTags {
    type Output = MaterialTags;
    fn bitor(self, other: MaterialTags) -> MaterialTags {
        MaterialTags(self.0 | other.0)
    }
}

/// One material: every system's view of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// A name for tools and logs.
    pub name: String,
    /// How it is drawn.
    pub render: RenderLayer,
    /// How it moves and collides.
    pub physics: PhysicsLayer,
    /// How it sounds.
    pub sound: SoundLayer,
    /// Gameplay tags.
    pub tags: MaterialTags,
}

impl Material {
    /// A material named `name` drawn as `render`, with default physics and sound (rock's) and
    /// no tags.
    pub fn new(name: &str, render: RenderLayer) -> Self {
        Self {
            name: name.to_owned(),
            render,
            physics: PhysicsLayer::default(),
            sound: SoundLayer::default(),
            tags: MaterialTags::default(),
        }
    }
}

/// The rows of a world's materials. Row 0 always exists: a plain grey default for anything
/// that names none.
#[derive(Clone, Debug)]
pub struct MaterialTable {
    rows: Vec<Material>,
}

impl Default for MaterialTable {
    fn default() -> Self {
        Self {
            rows: vec![Material::new("default", RenderLayer::default())],
        }
    }
}

impl MaterialTable {
    /// The default row.
    pub const DEFAULT: MaterialId = MaterialId(0);

    /// A table with only the default row.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a row.
    pub fn add(&mut self, material: Material) -> MaterialId {
        self.rows.push(material);
        MaterialId(self.rows.len() as u32 - 1)
    }

    /// The row `id`.
    pub fn get(&self, id: MaterialId) -> &Material {
        &self.rows[id.0 as usize]
    }

    /// The row `id`, to change (a layer set after the row was made, or weather's overrides).
    pub fn get_mut(&mut self, id: MaterialId) -> &mut Material {
        &mut self.rows[id.0 as usize]
    }

    /// The row named `name`, if any.
    pub fn find(&self, name: &str) -> Option<MaterialId> {
        self.rows
            .iter()
            .position(|m| m.name == name)
            .map(|i| MaterialId(i as u32))
    }

    /// Every row, in id order.
    pub fn rows(&self) -> &[Material] {
        &self.rows
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Always false: the default row is there.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

impl fmt::Display for MaterialId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "material {}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exponent_survives_the_trip_through_roughness() {
        for power in [4.0_f32, 14.0, 48.0, 200.0] {
            let layer = RenderLayer {
                roughness: RenderLayer::roughness_for_power(power),
                ..RenderLayer::default()
            };
            assert_eq!(layer.specular_power(), power);
        }
    }

    #[test]
    fn rougher_surfaces_have_wider_highlights() {
        let power = |roughness| {
            RenderLayer {
                roughness,
                ..RenderLayer::default()
            }
            .specular_power()
        };
        assert!(power(0.2) > power(0.5));
        assert!(power(0.5) > power(0.9));
        assert!(power(1.0) >= 0.0);
    }

    #[test]
    fn a_contour_names_its_layers_over_the_height_one_bit_each() {
        let contour = LayerContour::new(1, &[0, 5, 6], 2.5, 0.3);
        assert_eq!(contour.below, 1);
        assert_eq!(contour.above, 0b110_0001);
        assert_eq!(LayerContour::new(1, &[], 2.5, 0.0).above, 0);
        // The other layers under the height, the island's other beaches (#128).
        assert_eq!(contour.others, 0);
        let beaches = contour.with_others(&[13, 14]);
        assert_eq!(beaches.others, 0b110 << 12);
        assert_eq!((beaches.below, beaches.above), (1, 0b110_0001));
    }

    #[test]
    fn the_table_starts_with_its_default_row() {
        let mut table = MaterialTable::new();
        assert_eq!(table.len(), 1);
        assert_eq!(table.get(MaterialTable::DEFAULT).name, "default");
        let ice = table.add(Material::new(
            "ice",
            RenderLayer {
                class: ShadingClass::Ice,
                ..RenderLayer::default()
            },
        ));
        assert_eq!(ice, MaterialId(1));
        assert_eq!(table.find("ice"), Some(ice));
        assert_eq!(table.get(ice).render.class.index(), 1);
    }

    #[test]
    fn the_standard_class_comes_first_and_indices_follow_the_order() {
        // The renderer shades the first class over the whole target and the others in tiles.
        assert_eq!(ShadingClass::ALL[0], ShadingClass::Standard);
        for (i, class) in ShadingClass::ALL.iter().enumerate() {
            assert_eq!(class.index() as usize, i);
        }
    }

    #[test]
    fn tags_combine() {
        let tags = MaterialTags::SLIPPERY | MaterialTags::BUOYANT;
        assert!(tags.contains(MaterialTags::SLIPPERY));
        assert!(!tags.contains(MaterialTags::FLAMMABLE));
    }
}
