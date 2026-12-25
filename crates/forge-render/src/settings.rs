//! The renderer's shared settings (D-069): one name, one range and one line of help for each,
//! whichever demo registers it, in the `r.` group. A demo registers those its frame has, with
//! its own default (the best look for its scene: ACES for the asteroids' black space, AgX's
//! punchy look elsewhere), reads them every frame, and the console sets them; a flag given on the
//! command line sets one as `--set` does.

use forge_core::settings::Spec;

use forge_gpu::DlssMode;

use crate::display::Tonemap;
use crate::fsr::FsrMode;
use crate::meshlet::SwRaster;

/// [`aa`]'s choices.
pub const AA: &[&str] = &["off", "dlaa", "dlss", "fsr"];
/// [`aa`]: none.
pub const AA_OFF: usize = 0;
/// [`aa`]: NVIDIA's DLAA.
pub const AA_DLAA: usize = 1;
/// [`aa`]: NVIDIA's DLSS, rendering smaller ([`dlss_mode`]).
pub const AA_DLSS: usize = 2;
/// [`aa`]: AMD's FSR 3.1 at the window's size (D-070), on any GPU.
pub const AA_FSR: usize = 3;

/// Anti-aliasing.
pub fn aa(default: usize) -> Spec<usize> {
    Spec::choice(
        "r.aa",
        AA,
        default,
        "Anti-aliasing: off, dlaa (NVIDIA's DLAA at the window's size), dlss (rendering smaller, \
         r.dlss.mode), or fsr (AMD's FSR 3.1 at the window's size, any GPU). DLAA and DLSS need \
         the Streamline SDK and an RTX GPU; without them, FSR. A demo that does not upscale shows \
         dlss as dlaa.",
    )
}

/// [`aa_jitter`]'s choices: the jitter's positions at the shown size.
pub const AA_JITTER: &[&str] = &["8", "4"];

/// How many positions the anti-aliasing's jitter visits where the frame is drawn at its shown
/// size (#440, D-116): four since the owner's choice of 2026-12-12, as
/// [`crate::taa::NativeJitter`]'s default.
pub fn aa_jitter() -> Spec<usize> {
    Spec::choice(
        "r.aa.jitter",
        AA_JITTER,
        1,
        "The jitter's positions at the window's size (DLAA, FSR's anti-aliasing): 4 (a rotated \
         grid's, D-116), or 8 (Halton's, the cycle before it): a still image's leaf edges \
         shimmer twice as much, the same in motion. An upscaler keeps its own longer cycle.",
    )
}

/// [`aa_jitter`]'s positions for its choice `index`.
pub fn aa_jitter_of(index: usize) -> crate::taa::NativeJitter {
    if index == 1 {
        crate::taa::NativeJitter::RotatedGrid
    } else {
        crate::taa::NativeJitter::Halton
    }
}

/// Whether the cut-outs that grow fuller as they draw smaller do
/// ([`forge_core::material::UvMapping::fuller_far`], D-116): the leaves as shoots.
pub fn fuller_cutouts() -> Spec<bool> {
    Spec::bool(
        "r.cutouts.fuller",
        true,
        "Leaves that close their gaps as they draw smaller (the leaves as shoots, D-116): 0 \
         draws them as their map cuts them, to compare. Their impostors keep their bake.",
    )
}

/// [`dlss_mode`]'s choices: DLSS's upscaling modes, after DLAA in [`DlssMode::ALL`].
pub const DLSS_MODES: &[&str] = &["quality", "balanced", "performance", "ultra-performance"];

/// How much smaller DLSS renders, with [`aa`] at `dlss`.
pub fn dlss_mode(default: DlssMode) -> Spec<usize> {
    Spec::choice(
        "r.dlss.mode",
        DLSS_MODES,
        dlss_mode_index(default),
        "How much smaller DLSS renders with r.aa dlss: quality, balanced, performance, \
         ultra-performance.",
    )
}

/// [`dlss_mode`]'s choice for `mode` (DLAA: quality's).
pub fn dlss_mode_index(mode: DlssMode) -> usize {
    DlssMode::ALL[1..]
        .iter()
        .position(|&m| m == mode)
        .unwrap_or(0)
}

/// The mode of [`dlss_mode`]'s choice `index`.
pub fn dlss_mode_of(index: usize) -> DlssMode {
    DlssMode::ALL[1..]
        .get(index)
        .copied()
        .unwrap_or(DlssMode::Quality)
}

/// [`fsr_mode`]'s choices: [`FsrMode::ALL`]'s names.
pub const FSR_MODES: &[&str] = &[
    "native",
    "quality",
    "balanced",
    "performance",
    "ultra-performance",
];

/// How much smaller FSR renders, with [`aa`] at `fsr` (D-070).
pub fn fsr_mode(default: FsrMode) -> Spec<usize> {
    Spec::choice(
        "r.fsr.mode",
        FSR_MODES,
        fsr_mode_index(default),
        "How much smaller FSR renders with r.aa fsr: native (its anti-aliasing at the window's \
         size), quality (1.5 times smaller), balanced (1.7), performance (2), ultra-performance \
         (3).",
    )
}

/// [`fsr_mode`]'s choice for `mode`.
pub fn fsr_mode_index(mode: FsrMode) -> usize {
    FsrMode::ALL.iter().position(|&m| m == mode).unwrap_or(0)
}

/// The mode of [`fsr_mode`]'s choice `index`.
pub fn fsr_mode_of(index: usize) -> FsrMode {
    FsrMode::ALL.get(index).copied().unwrap_or_default()
}

/// [`fsr_sharpen`]'s default in every demo: on (D-070).
pub const FSR_SHARPEN: bool = true;
/// [`fsr_sharpness`]'s default in every demo. At 0.5 a still edge is nearly an ideal pixel's
/// (MTF50 0.58 against 0.52 unsharpened) and the city shimmers less than under DLAA; at 0.75 it
/// shimmers more (D-070).
pub const FSR_SHARPNESS: f64 = 0.5;

/// [`fsr_velocity_factor`]'s default in every demo (the owner, 2026-12-09, #414): the forest
/// turning 2 px a frame flickers on 1.37 % of its pixels against 2.11 % at AMD's 1 (DLAA 0.80 %),
/// for a tenth of a near bush's detail in the turn; 0 steadies it to 0.93 % but softens it by
/// more than a quarter (D-070).
pub const FSR_VELOCITY_FACTOR: f64 = 0.1;

/// How soon FSR's accumulation lets go of its history on moving pixels (D-070, #414).
pub fn fsr_velocity_factor(default: f64) -> Spec<f64> {
    Spec::float(
        "r.fsr.velocity_factor",
        default,
        0.0..=1.0,
        "How soon FSR lets go of its history where the image moves, AMD's scale: 1 (AMD's \
         default) keeps moving foliage sharp but flickering, 0 steadiest but softer in a turn.",
    )
}

/// FSR's image sharpened by AMD's RCAS after the accumulation (D-070).
pub fn fsr_sharpen(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.fsr.sharpen",
        default,
        "FSR's image sharpened by AMD's RCAS (D-070); r.fsr.sharpness sets how much.",
    )
}

/// How strongly RCAS sharpens FSR's image, on AMD's scale.
pub fn fsr_sharpness(default: f64) -> Spec<f64> {
    Spec::float(
        "r.fsr.sharpness",
        default,
        0.0..=1.0,
        "How strongly RCAS sharpens FSR's image, AMD's scale: 0 is two stops below its strongest, \
         1 its strongest.",
    )
}

/// [`tonemap`]'s choices, in [`Tonemap::ALL`]'s order, then the analytic reference and a
/// scene's grading table (D-100).
pub const TONEMAPS: &[&str] = &[
    "agx",
    "agx-punchy",
    "aces",
    "neutral",
    "aces2",
    "aces-narkowicz",
    "aces2-analytic",
    "lut",
];

/// The tone curve.
pub fn tonemap(default: Tonemap) -> Spec<usize> {
    Spec::choice(
        "r.tonemap",
        TONEMAPS,
        tonemap_index(default),
        "The tone curve: agx, agx-punchy, aces, neutral, aces2, aces-narkowicz (Falcor's) \
         (aces2-analytic, the reference; lut, a scene's own grading table, D-100); toggle \
         steps through them.",
    )
}

/// [`tonemap`]'s choice for `t`.
pub fn tonemap_index(t: Tonemap) -> usize {
    TONEMAPS.iter().position(|&n| n == t.name()).unwrap_or(0)
}

/// The curve of [`tonemap`]'s choice `index`.
pub fn tonemap_of(index: usize) -> Tonemap {
    TONEMAPS
        .get(index)
        .and_then(|n| n.parse().ok())
        .unwrap_or_default()
}

/// Bloom.
pub fn bloom(default: bool) -> Spec<bool> {
    Spec::bool("r.bloom", default, "Bloom; r.bloom.strength sets how much.")
}

/// Bloom's share of the shown image (`--bloom`).
pub fn bloom_strength(default: f64) -> Spec<f64> {
    Spec::float(
        "r.bloom.strength",
        default,
        0.0..=1.0,
        "Bloom's share of the shown image.",
    )
}

/// The metered exposure's compensation.
pub fn exposure_compensation(default: f64) -> Spec<f64> {
    Spec::float(
        "r.exposure.compensation",
        default,
        -8.0..=8.0,
        "The metered exposure's compensation in stops: positive brighter.",
    )
}

/// The player's brightness (#377, the menu's display page): stops added to the metered
/// exposure's compensation, the scene's own kept; a fixed exposure stays as it is set.
pub fn brightness() -> Spec<f64> {
    Spec::float(
        "r.brightness",
        0.0,
        -2.0..=2.0,
        "The player's brightness in stops, added to the metered exposure's compensation: \
         positive brighter.",
    )
}

/// A night's exposure floor (`AutoExposure::night_floor`, research/home-lighting.md §8.2, D-080).
pub fn exposure_night_floor(default: f64) -> Spec<f64> {
    Spec::float(
        "r.exposure.night_floor",
        default,
        -6.0..=8.0,
        "At night, the least EV100 the exposure takes: 1 shows a lit village as a photographer \
         would, its lamps and windows not blown out; -6 keys the night on the moonlight alone.",
    )
}

/// [`local_exposure`]'s choices.
pub const LOCAL_EXPOSURE: &[&str] = &["off", "on", "view"];

/// Local exposure (D-067).
pub fn local_exposure(default: usize) -> Spec<usize> {
    Spec::choice(
        "r.exposure.local",
        LOCAL_EXPOSURE,
        default,
        "Local exposure (D-067): a dark room beside a sunlit doorway lifted; view shows its gain \
         in false colours.",
    )
}

/// Ambient occlusion (GTAO).
pub fn ao(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.ao",
        default,
        "Ambient occlusion of the sky's light (GTAO).",
    )
}

/// How far the occlusion reaches.
pub fn ao_radius(default: f64) -> Spec<f64> {
    Spec::float(
        "r.ao.radius",
        default,
        0.05..=16.0,
        "How far the ambient occlusion reaches, metres.",
    )
}

/// How far the occlusion reaches under D-088's traced bounce (`r.gi.trace`).
pub fn ao_contact(default: f64) -> Spec<f64> {
    Spec::float(
        "r.ao.contact",
        default,
        0.05..=16.0,
        "How far the ambient occlusion reaches where the traced bounce lights the scene, metres: \
         the contacts its denoiser blurs, the bounce's rays seeing the rest.",
    )
}

/// The textures' mip bias, stops (`MeshletRenderer::texture_lod_bias`): below 0 a sharper level
/// (NVIDIA's DLSS guide: log2(render / output) − 1, so −1 under DLAA, its jitter averaging the
/// finer texels).
pub fn texture_lod_bias(default: f64) -> Spec<f64> {
    Spec::float(
        "r.textures.lod_bias",
        default,
        -3.0..=3.0,
        "The textures' mip bias, stops: below 0 sharper (DLSS asks for -1 under DLAA).",
    )
}

/// A debug view of the standard rows' shading inputs (D-086).
pub fn show_input(default: i64) -> Spec<i64> {
    Spec::int(
        "r.show.input",
        default,
        0..=6,
        "A shading input instead of the light: 1 albedo, 2 roughness, 3 metalness, 4 normal, \
         5 the highlight's widening (Toksvig red, geometry green), 6 F0; 0 none.",
    )
}

/// The probe debug view (`Probes::set_debug`): what the probes a surface's light comes from did
/// at their last update.
pub fn show_probes(default: i64) -> Spec<i64> {
    Spec::int(
        "r.show.probes",
        default,
        0..=3,
        "The probes a surface's light comes from: 1 their state (red young or reset, green \
         settled, blue a settled one whose update lowered what it keeps), 2 how much their last \
         update changed their irradiance, 3 their distances (black 0.01 % to red 10 %); 0 none.",
    )
}

/// How many frames the sun's shadows' denoiser steadies over (#337, SIGMA's stabilisation).
pub fn shadow_history(default: i64) -> Spec<i64> {
    Spec::int(
        "r.shadows.history",
        default,
        0..=7,
        "Frames the sun's shadows' denoiser (SIGMA) steadies over: fewer keep a moving caster's \
         shadow from trailing behind it, more steady a still penumbra.",
    )
}

/// The ambient occlusion's thin occluder compensation (XeGTAO's).
pub fn ao_thin(default: f64) -> Spec<f64> {
    Spec::float(
        "r.ao.thin",
        default,
        0.0..=8.0,
        "How much more a sample's distance along the view counts in the ambient occlusion's \
         falloff (0: none): what stands free before a surface, a railing's bars before their \
         wall, then shades it less. Where the occlusion reaches r.ao.radius, not under the \
         traced bounce.",
    )
}

/// The ambient occlusion's thin occluders left out (D-117).
pub fn ao_thin_materials(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.ao.thin_materials",
        default,
        "The ambient occlusion counts no thin occluder (a railing's bars, a post) as an occluder; \
         off, they shade what is behind them as a panel would.",
    )
}

/// What the ambient occlusion leaves out near the camera (#337).
pub fn ao_ignore_nearer(default: f64) -> Spec<f64> {
    Spec::float(
        "r.ao.ignore_nearer",
        default,
        0.0..=2.0,
        "The ambient occlusion leaves out what stands nearer the camera than this, metres (0: \
         nothing): a first-person weapon or hands then cast no dark halo on the wall behind them.",
    )
}

/// The share of the way the automatic exposure follows the shade by day, outdoors
/// (`AutoExposure::shade_adapt`).
pub fn exposure_shade_adapt(default: f64) -> Spec<f64> {
    Spec::float(
        "r.exposure.shade_adapt",
        default,
        0.0..=1.0,
        "By day, outdoors, how far the automatic exposure follows a scene darker than the open \
         daylight (a wood, an arcade): 1 all the way, so the shade looks as bright as the open; \
         less keeps it darker and the sky beyond it from going white. Rooms adapt fully.",
    )
}

/// How fast the automatic exposure brightens the image when the scene darkens (#336).
pub fn exposure_speed_brighten(default: f64) -> Spec<f64> {
    Spec::float(
        "r.exposure.speed_brighten",
        default,
        0.05..=20.0,
        "How fast the automatic exposure brightens the image when the scene gets darker (walking \
         into a dark room), per second: most of the way in about 2 / speed seconds.",
    )
}

/// How fast the automatic exposure darkens the image when the scene brightens (#336).
pub fn exposure_speed_darken(default: f64) -> Spec<f64> {
    Spec::float(
        "r.exposure.speed_darken",
        default,
        0.05..=20.0,
        "How fast the automatic exposure darkens the image when the scene gets brighter (walking \
         out into the sun), per second: most of the way in about 2 / speed seconds.",
    )
}

/// The probes' diffuse light.
pub fn probes(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.probes",
        default,
        "The light probes' diffuse light, bounces included.",
    )
}

/// The sky's light.
pub fn sky_light(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.sky_light",
        default,
        "The sky's light on the surfaces, besides the sun's.",
    )
}

/// The sun's ray-traced shadows.
pub fn shadows(default: bool) -> Spec<bool> {
    Spec::bool("r.shadows", default, "The sun's ray-traced shadows.")
}

/// The sky's reflection in glass and at grazing angles.
pub fn sky_reflections(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.reflections.sky",
        default,
        "The sky's reflection in glass, water and at grazing angles.",
    )
}

/// The most the finest probe cascade stands ahead along the view, as far as it reaches (D-088).
pub fn gi_probe_ahead(default: f64) -> Spec<f64> {
    Spec::float(
        "r.gi.probe_ahead",
        default,
        0.0..=64.0,
        "The most metres ahead along the view the finest probe cascade stands, as far as the view \
         reaches (D-088); 0 round the camera.",
    )
}

/// D-088's diffuse bounce traced per pixel before the resolve.
pub fn gi_trace(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.gi.trace",
        default,
        "The diffuse light from one ray a pixel to the scene's end, the probes' light at its hit, \
         denoised by NRD's REBLUR (D-088), in place of the probes' and the occlusion; without NRD \
         the probes light alone.",
    )
}

/// [`gi_cache`]'s choices (0 and 1 as the setting's `false` and `true` were).
pub const GI_CACHES: &[&str] = &["off", "port", "sharc", "auto", "nrc"];
/// [`gi_cache`]: the probes' light at the bounce's hits.
pub const GI_CACHE_OFF: usize = 0;
/// [`gi_cache`]: Forge's port of Solari's world cache on kajiya's index ([`crate::SurfaceCache`]).
pub const GI_CACHE_PORT: usize = 1;
/// [`gi_cache`]: NVIDIA's SHaRC ([`crate::Sharc`]).
pub const GI_CACHE_SHARC: usize = 2;
/// [`gi_cache`]: SHaRC where the bounce's hit is indoors, the probes elsewhere (D-090: indoors
/// SHaRC was three to five times nearer the path tracer than the probes, outdoors it cost without
/// gaining).
pub const GI_CACHE_AUTO: usize = 3;
/// [`gi_cache`]: NVIDIA's NRC, D-088's trial ([`crate::NrcCache`]; NVIDIA's GPUs).
pub const GI_CACHE_NRC: usize = 4;

/// D-088's surface cache read where the bounce's rays meet a surface.
pub fn gi_cache(default: usize) -> Spec<usize> {
    Spec::choice(
        "r.gi.cache",
        GI_CACHES,
        default,
        "The light where the bounce's rays meet a surface, measured on the surfaces round the \
         camera (their bounces after), in place of the probes', whose probes float in the air: \
         off (the probes), port (D-088's port of Solari's world cache), sharc (NVIDIA's SHaRC, \
         whose headers the shaders include from `sharc-sdk/`; without them, or on a GPU without \
         16-bit storage or 64-bit atomics, the probes), auto (SHaRC indoors, in a house's rooms \
         or a scene declared indoors, the probes elsewhere: D-090; the default, but in a scripted \
         run, FORGE_CFG=none or --no-cfg, which keeps the probes for images equal from run to \
         run) or nrc (NVIDIA's NRC, a trial: its library in `nrc-sdk/bin`, `tools/fetch-nrc.sh`, \
         on NVIDIA's GPUs; without them the probes). Under `r.gi.trace` only.",
    )
}

/// D-088's references for the diffuse light round each pixel: measures, far from real time.
pub fn gi_reference(default: i64) -> Spec<i64> {
    Spec::int(
        "r.gi.reference",
        default,
        0..=8,
        "The diffuse light from 32 rays a pixel (D-088, slow): 1 to 2 m and the probes past them, \
         2 one bounce traced and the probes after, 3 two bounces, 4 a path without the probes, \
         5 to 8 that path stopped after 1 to 4 bounces with nothing after (Falcor's \
         BISTRO_BOUNCES, #373); 0 the probes.",
    )
}

/// GGX without its multiple-scattering compensation (D-086).
pub fn single_scatter(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.specular.single_scatter",
        default,
        "GGX without its multiple-scattering compensation, as Falcor's (rough metals darker).",
    )
}

/// The mirror rays against the scene.
pub fn ray_reflections(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.reflections.rays",
        default,
        "Mirror rays against the scene in the smooth surfaces.",
    )
}

/// The decals' mirror rays (#395).
pub fn decal_reflections(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.reflections.decals",
        default,
        "Mirror rays from the surfaces decals make smooth (puddles); off, their sky's light alone.",
    )
}

/// The sheers behind the clear panes (D-080 step 2).
pub fn glass_sheers(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.glass.sheers",
        default,
        "The sheers households hang behind their windows' clear glass; off, every pane bare.",
    )
}

/// Without probes, the street cubes in the panes' mirror and in their cloths' colour (#464).
pub fn glass_cubes(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.glass.cubes",
        default,
        "Without rays: a pane seen from the street mirrors what the street cubes hold, and its \
         cloths take their colour; off, the open sky's, a pale blue pane.",
    )
}

/// The curtains households draw for the night behind the clear panes (D-080 step 2).
pub fn glass_curtains(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.glass.curtains",
        default,
        "The curtains households draw across their windows for the night; off, none is drawn.",
    )
}

/// D-110: stochastic ray-fade candidate testing for instances crossing a D-106 handover.
pub fn ray_fade(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.rays.fade",
        default,
        "Rays meet fading instances by chance matching their drawn share during D-106 hand-overs (D-110).",
    )
}

/// Relief marched from the rows' height maps (D-107).
pub fn pom(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.pom",
        default,
        "Relief inside surfaces from their height maps (parallax occlusion). Rows without a height \
         map are not touched; rays, depth and motion vectors stay the mesh's.",
    )
}

/// The most steps of the relief's march along the view.
pub fn pom_steps(default: i64) -> Spec<i64> {
    Spec::int(
        "r.pom.steps",
        default,
        4..=i64::from(crate::parallax::RELIEF_STEPS_MOST),
        "The most steps the relief's march takes along the view, at a grazing angle.",
    )
}

/// The steps of the relief's shadow along the sun and the strongest lamp.
pub fn pom_shadow_steps(default: i64) -> Spec<i64> {
    Spec::int(
        "r.pom.shadow_steps",
        default,
        0..=i64::from(crate::parallax::RELIEF_SHADOW_STEPS_MOST),
        "Steps of the relief's own shadow along the sun and the strongest lamp; 0: no self-shadow.",
    )
}

/// Where the relief starts to fade.
pub fn pom_fade(default: f64) -> Spec<f64> {
    Spec::float(
        "r.pom.fade",
        default,
        -2.0..=8.0,
        "The level of detail of the height map the relief starts to fade at (0: a texel a pixel), \
         gone two levels on: higher keeps it further away, and shimmers sooner.",
    )
}

/// Every row's relief depth times this.
pub fn pom_scale(default: f64) -> Spec<f64> {
    Spec::float(
        "r.pom.scale",
        default,
        0.0..=4.0,
        "Every row's relief depth times this (1: as authored; 0: flat, for comparing).",
    )
}

/// How much of its micro-shadow an occlusion map casts.
pub fn micro_ao(default: f64) -> Spec<f64> {
    Spec::float(
        "r.micro.ao",
        default,
        0.0..=1.0,
        "How much of its micro-shadow an occlusion map casts on the sun's and the lamps' light \
         (0: none, as before; 1: all of it).",
    )
}

/// A mapped normal's terminator softened.
pub fn micro_bump(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.micro.bump",
        default,
        "Soften a mapped normal's terminator against its surface's, so bumps stop catching a \
         light their surface turns from.",
    )
}

/// How an occlusion map joins the screen's.
pub const AO_MATERIAL: &[&str] = &["multiply", "min"];

/// How an occlusion map joins the screen's occlusion.
pub fn ao_material(default: usize) -> Spec<usize> {
    Spec::choice(
        "r.ao.material",
        AO_MATERIAL,
        default,
        "How a material's occlusion map joins the screen's (GTAO) on the sky's and the probes' \
         light: multiply, as before, or min, which does not darken twice a crevice both see.",
    )
}

/// The mirrors' motion vectors moved towards their reflections.
pub fn reflection_motion(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.reflections.motion",
        default,
        "The smooth surfaces' motion vectors moved towards what they reflect, so the upscaler \n         follows the reflections; off, the surfaces.",
    )
}

/// The sun's disc at its true size.
pub fn sun_disc(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.sun.disc",
        default,
        "The sun as a disc of its true size (soft shadows); off, a point.",
    )
}

/// Occlusion culling.
pub fn occlusion(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.cull.occlusion",
        default,
        "Two-pass occlusion culling against the depth pyramid; off, the same \
         pixels.",
    )
}

/// Normal-cone culling.
pub fn cone(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.cull.cone",
        default,
        "Back-facing clusters culled by their normal cones; off, the same pixels.",
    )
}

/// Translucent surfaces' light through them.
pub fn translucency(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.translucency",
        default,
        "Light through thin translucent surfaces.",
    )
}

/// Level of detail.
pub fn lod(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.lod",
        default,
        "Level of detail by the clusters' projected error; off, the finest.",
    )
}

/// The error in pixels a cluster may show.
pub fn lod_error(default: f64) -> Spec<f64> {
    Spec::float(
        "r.lod.error",
        default,
        0.125..=16.0,
        "The error in pixels a cluster may show before a finer one is drawn.",
    )
}

/// [`sw_raster`]'s choices.
pub const SW_RASTER: &[&str] = &["off", "auto", "on"];

/// The software rasteriser.
pub fn sw_raster(default: SwRaster) -> Spec<usize> {
    Spec::choice(
        "r.sw_raster",
        SW_RASTER,
        sw_raster_index(default),
        "Small triangles rasterised in compute: off, auto (when enough dense triangles repay \
         it), on.",
    )
}

/// [`sw_raster`]'s choice for `mode`.
pub fn sw_raster_index(mode: SwRaster) -> usize {
    match mode {
        SwRaster::Off => 0,
        SwRaster::Auto => 1,
        SwRaster::On => 2,
    }
}

/// The mode of [`sw_raster`]'s choice `index`.
pub fn sw_raster_of(index: usize) -> SwRaster {
    match index {
        0 => SwRaster::Off,
        2 => SwRaster::On,
        _ => SwRaster::Auto,
    }
}

/// A debug view: `r.show.NAME`, off by default.
pub fn show(name: &'static str, help: &str) -> Spec<bool> {
    show_default(name, false, help)
}

/// A debug view on by default: the meshlets bench shows its meshlets' colours.
pub fn show_default(name: &'static str, default: bool, help: &str) -> Spec<bool> {
    Spec::bool(&format!("r.show.{name}"), default, help)
}

/// Frustum culling.
pub fn frustum(default: bool) -> Spec<bool> {
    Spec::bool(
        "r.cull.frustum",
        default,
        "Instances and clusters outside the view culled; \
         off, the same pixels.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_map_both_ways() {
        for t in Tonemap::ALL
            .into_iter()
            .chain([Tonemap::Aces2Analytic, Tonemap::SceneLut])
        {
            assert_eq!(tonemap_of(tonemap_index(t)), t, "{}", t.name());
        }
        for mode in [SwRaster::Off, SwRaster::Auto, SwRaster::On] {
            assert_eq!(sw_raster_of(sw_raster_index(mode)), mode);
        }
        for mode in &DlssMode::ALL[1..] {
            assert_eq!(dlss_mode_of(dlss_mode_index(*mode)), *mode);
        }
        assert_eq!(DLSS_MODES.len(), DlssMode::ALL.len() - 1);
        for (index, mode) in FsrMode::ALL.into_iter().enumerate() {
            assert_eq!(FSR_MODES[index], mode.name());
            assert_eq!(fsr_mode_of(fsr_mode_index(mode)), mode);
        }
    }

    #[test]
    fn the_names_register() {
        let mut s = forge_core::settings::Settings::new();
        s.add(aa(AA_FSR));
        s.add(tonemap(Tonemap::AgXPunchy));
        s.add(show("ao", "the occlusion"));
        assert_eq!(
            s.info("r.tonemap").map(|v| v.value_text()).as_deref(),
            Some("agx-punchy")
        );
        assert!(s.info("r.show.ao").is_some());
    }
}
