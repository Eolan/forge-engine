//! `city-blocks` — the Phase 1 closing demo (issue #13), built in steps. The twenty
//! procedural props of the city set (0.5 to 3 M triangles each, issue #34) and a 4 km
//! terrain (8 M triangles) are cooked into cluster DAGs once and cached on disk
//! (`cache/meshes/`); a compute pass places a million instances of the props over the terrain
//! (issue #35): a street grid of buildings, lamp posts and plazas, and rocks over the hills
//! around it. Their cluster pages stream from the cache files through a GPU pool as the LOD
//! cut asks for them (issue #36); `--fly` flies a loop at 300 m/s through TAA (issue #13).
//! `--gallery` shows the twenty props side by side instead, `--island SEED` the island (`island`).
//! It is also the shared app other demos run their own scenes in ([`scenario`], [`run`]):
//! `physics-lab`'s (issue #136, #216).
//!
//! Controls: WASD/QE move, Shift fast, right mouse look, L cluster LOD, K LOD colours, M
//! cluster colours, O occlusion, R software rasteriser, H show what it drew, [ / ] LOD
//! threshold, T TAA, B bloom, J shadows, I sky light, N ambient occlusion, V its view, F sky
//! reflections, Y mirror rays in the glass and the water, Z soft or hard shadows, Tab wireframe,
//! G tone curve, Esc quit.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches, Parser};
use forge_app::{AppConfig, Context, Demo, Finish, FlyCamera, FrameInfo, HdrMode, Input, Setup};

use forge_core::material::{
    LayerContour, Material, MaterialId, MaterialTable, RenderLayer, ShadingClass, TextureId,
};
use forge_geom::MeshletMesh;
use forge_geom::cache::cook_cached;
use forge_geom::city::{Heightfield, Lathe, PropKind, PropSpec, Terrain, city_props};
use forge_geom::stone::{Stone, StoneShape};
use forge_procgen::{Field2, Ocean, OceanParams, ShoreProfile, ShoreTrain};
use forge_render::material::TextureSet;
use forge_render::meshlet::{DrawParams, MeshId};
use forge_render::placement::{self, CityLayout, CityMeshes, Ground};
use forge_render::textures::{self, TextureData};
use forge_render::{
    AmbientLight, Atmosphere, AtmosphereParams, AutoExposure, Bloom, CloudParams, Clouds,
    CullCamera, CullFlags, FrameStats, GroundSky, Gtao, GtaoParams, HdrOutput, LampShadows,
    LiquidDrawParams, LiquidStats, LiquidTank, LocalExposure, LocalExposureSettings,
    LuminanceMeter, MeshletRenderer, MeshletScene, MeshletSceneBuilder, ProbeParams, Probes,
    Residency, SkyParams, SplashParams, SplashSource, Starfield, StartView, StreamingConfig,
    StreamingStats, SwRaster, Taa, TaaFrame, Tonemap, WaterCascadeDesc, WaterCascades,
    WaterCaustics, WaterLake, WaterMouth, WaterPool, WaterRiverPoint, WaterShore, WaterShoreTrain,
    WaterSplashes, WaterStone, WaterSurface, WaterSurfaceParams, WaterWakes, exposure_from_ev100,
    sh_irradiance,
};
use forge_task::TaskPool;
use forge_terrain::{
    DrawnGround, ISLAND_TILES, IslandWater, SCREE_RUBBLE, drawn_factor, island_bank_stones,
    island_drawn, island_heights, island_layer, island_layers, island_stones, island_tiles,
    island_water,
};
use glam::{Mat4, Quat, Vec2, Vec3};
use winit::keyboard::KeyCode;

mod afloat;
pub mod character;
mod island_demo;
pub mod island_sand;
pub mod island_walk;
pub mod scenario;
pub mod traction;
mod vars;
pub mod walker;
mod world;
pub mod world_sound;

use afloat::Barrels;
use scenario::{Backdrop, Running, Scenario};
use world::world;

/// A scene's fog (D-099): its passes, its boxes and lamps of the fog alone in the scene frame, and
/// its environment's fog everywhere.
struct SceneFog {
    volume: forge_render::FogVolume,
    boxes: Vec<forge_render::FogBox>,
    lamps: Vec<forge_render::lamps::Lamp>,
    environment: Option<scenario::FogEnvironment>,
}

/// How far the fog's froxels reach from the camera, metres (D-099): a room and the street beyond.
const FOG_FAR: f32 = 64.0;
/// The fog's phase: a little forward scattering, so lamps seen through it glow.
const FOG_ANISOTROPY: f32 = 0.2;

/// The shared app's flags: the city's, the gallery's, the island's and the renderer's (a demo's
/// own scene adds its own, #216).
#[derive(Parser, Debug, Clone)]
#[command(about = "City blocks: the prop gallery")]
pub struct Args {
    #[command(flatten)]
    settings: forge_app::SettingsArgs,
    /// Vertical sync.
    #[arg(long)]
    vsync: bool,
    /// Vulkan validation layer.
    #[arg(long)]
    validate: bool,
    /// No sound (#318): the app opens no audio device. Scripted runs (`--frames`, a capture)
    /// never do; `FORGE_SOUND=0` and `snd.volume 0` silence it too.
    #[arg(long)]
    no_sound: bool,
    /// Writes the run's sound to this WAV file (48 kHz float) instead of playing it: scripted runs
    /// too, never a device. For checks of what a scene sounds like.
    #[arg(long)]
    sound_record: Option<PathBuf>,
    /// A 2× lens, a crosshair and a translucent panel drawn by the HUD (#328): the check of the game's HUD
    /// layer.
    #[arg(long, hide = true)]
    hud_test: bool,
    /// Exit after this many frames.
    #[arg(long)]
    frames: Option<u64>,
    /// Write a PNG of frame `--capture-frame` to this path.
    #[arg(long)]
    capture: Option<PathBuf>,
    /// Which frame to capture.
    #[arg(long, default_value_t = 60)]
    capture_frame: u64,
    /// Name what these pixels of the picture show at frame `--capture-frame` (`scene.what`,
    /// #409): `x,y` from its top left, up to eight pairs (`--what 640,360,1200,400`). The
    /// answers are logged two frames later: `--frames` at least `--capture-frame` + 3.
    #[arg(long, value_delimiter = ',')]
    what: Vec<f32>,
    /// Also capture every N-th frame (`<capture stem>-NNNNN.png`), for a sequence (LOD pops,
    /// `imgdiff --then`).
    #[arg(long)]
    capture_every: Option<u64>,
    /// Also write frame `--capture-frame`'s scene light before the tone curve, cd/m² per
    /// channel, as a Radiance HDR file: to compare with a path tracer's linear output (D-083).
    #[arg(long)]
    capture_linear: Option<PathBuf>,
    /// The island's stones' weight of their normals when they are cooked (#131), per metre of
    /// their size: metres of error per unit of normal change and metre (`CookOptions`; the
    /// asteroids' `--lod-normals`). 0 cooks them by their geometry alone, as before; 2 halves
    /// the pops of 0 along a glide past the granite's stones.
    #[arg(long, default_value_t = 2.0)]
    stone_normals: f32,
    /// Scripted camera: circle the gallery (for headless comparisons).
    #[arg(long)]
    orbit: bool,
    /// Projected LOD error a drawn cluster may have, in pixels.
    #[arg(long, default_value_t = 1.0)]
    lod_error: f32,
    /// Draw the full-detail clusters only (L toggles it).
    #[arg(long)]
    no_lod: bool,
    /// Start with occlusion culling off (O toggles it).
    #[arg(long)]
    no_occlusion: bool,
    /// The software rasteriser: auto, on or off (R cycles them).
    #[arg(long, default_value = "auto")]
    sw_raster: SwRaster,
    /// Instance occlusion (issue #38): auto (while most instances in the frustum are hidden),
    /// on or off. Every mode must give the same image (A/B harness).
    #[arg(long, default_value = "auto")]
    instance_occlusion: forge_render::InstanceOcclusion,
    /// Cull the instances one by one instead of by cells of 64 first (issue #38; cells only
    /// in scenes of 65 536 instances or more). Both ways must give the same image.
    #[arg(long)]
    no_instance_cells: bool,
    /// The culling-error view: what culling rejected drawn in red (the A/B harness; with
    /// instance occlusion and cells, issue #38).
    #[arg(long)]
    show_culled: bool,
    /// Dense clusters: fewer pixels of bounding rectangle than this per triangle.
    #[arg(long, default_value_t = forge_render::meshlet::SW_RASTER_DEFAULT_AREA)]
    sw_raster_area: f32,
    /// Fixed exposure value at ISO 100: 14, a stop over sunny 16, for AgX's punchy look.
    #[arg(long, default_value_t = 14.0)]
    ev100: f32,
    /// The metered exposure's compensation in stops: positive brighter, negative darker (the
    /// sunlit parts of a view metered on its shade then clip less). A stop by default, for AgX's
    /// punchy look, which darkens the mid-tones; by day, the scene's look may set its own (D-089).
    #[arg(long, allow_hyphen_values = true)]
    exposure_compensation: Option<f32>,
    /// The fractions of the sorted pixels the exposure meters, `LOW,HIGH` (0.5,0.98 by default:
    /// the brighter half without the brightest highlights).
    #[arg(long, value_parser = parse_pair)]
    meter_band: Option<(f32, f32)>,
    /// Keep `--ev100` under `--day` and `--time-of-day` instead of metering the scene (frames
    /// compared at one exposure).
    #[arg(long)]
    fixed_exposure: bool,
    /// Local exposure (D-067, #275): a dark hall beside a sunlit doorway lifted, the doorway
    /// lowered a little, by a gain read per pixel from a bilateral grid of this frame's log
    /// luminance (X cycles it off, on, and on with the gain in false colours). On by default in
    /// the scenes whose look asks for it (the village, #275), off elsewhere.
    #[arg(long)]
    local_exposure: bool,
    /// No local exposure in a scene whose look turns it on (the village, #275).
    #[arg(long, conflicts_with = "local_exposure")]
    no_local_exposure: bool,
    /// Local exposure's contrasts `SHADOWS,HIGHLIGHTS` around middle grey (0.7,0.85 by default;
    /// 1 leaves that side as it is). Turns local exposure on.
    #[arg(long, value_parser = parse_contrasts)]
    local_exposure_contrast: Option<(f32, f32)>,
    /// Show local exposure's gain in false colours, blue where it lifts and red where it
    /// darkens, full at 2 EV. Turns local exposure on.
    #[arg(long)]
    local_exposure_view: bool,
    /// Local exposure's share of the wide Gaussian in the base, the grid's the rest (0.6): 0 the
    /// grid alone, 1 the Gaussian alone, for measuring halos (D-067). Turns local exposure on.
    #[arg(long, hide = true)]
    local_exposure_blend: Option<f32>,
    /// Tone curve: agx, agx-punchy, aces, aces2 or neutral (G cycles them). AgX's punchy look by
    /// default, a stop brighter: the owner's pick (2026-10-10); a scene's look may pick its own
    /// (the Bistro ACES, as its authors' renders, D-084).
    #[arg(long)]
    tonemap: Option<Tonemap>,
    /// HDR output: off, hdr10, scrgb or offscreen (the console's app.hdr switches it at run time,
    /// app.hdr.peak steps the peak, app.calibrate opens the calibration pages). HDR10 and scRGB
    /// need the OS to show the display in HDR; offscreen previews an HDR10 image on any monitor.
    /// ACES 2.0 (r.tonemap aces2) is the curve made for it.
    #[arg(long, default_value = "off")]
    hdr: HdrMode,
    /// The paper-white offset in HDR: stops added to the scene before ACES 2.0 (0, the
    /// Academy's look).
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    hdr_stops: f32,
    /// The UI's white in HDR, in nits (by default the calibration's, else the OS's SDR white,
    /// else 203).
    #[arg(long)]
    hdr_ui_white: Option<f32>,
    /// Supersample 2 × 2 (D-045, for screenshots): the frame drawn at twice the window's width
    /// and height and filtered down, about four times the cost.
    #[arg(long)]
    ssaa: bool,
    /// Force the profiling overlay on (also in scripted runs). F1 toggles it.
    #[arg(long)]
    overlay: bool,
    /// Draw through the indirect-count fallback: the device is created without mesh shaders.
    #[arg(long)]
    force_fallback: bool,
    /// Cook every prop again, ignoring (and replacing) the cache.
    #[arg(long)]
    recook: bool,
    /// Start framed on this prop (its name in the log, e.g. `fountain`; the gallery only).
    #[arg(long)]
    focus: Option<String>,
    /// Start the camera at `x,y,z,yaw,pitch`: metres, then degrees (yaw 0 looks north, along
    /// −z; 90 west; pitch up is positive), e.g. `--view=-8,1.7,1135,-50,10` in a street.
    #[arg(long, value_delimiter = ',', allow_hyphen_values = true)]
    view: Option<Vec<f32>>,
    /// Move the scene this far from the world's origin along every axis, metres (issue #93): the
    /// terrain, the instances, the camera and its paths go together (`--view` stays in the
    /// scene's metres), so a renderer without a precision limit would draw the same image. The
    /// renderer keeps positions in f32, whose spacing grows with the distance (the log prints
    /// it): the image drifts, the farther the more.
    #[arg(long, default_value_t = 0.0)]
    origin: f32,
    /// Draw the island of `forge-procgen` (`docs/demos/island.md`) instead of the city: a
    /// 16 km island generated from this seed, its heightfield cooked into a cluster DAG like the
    /// city's ground and cached. The first start generates it (a minute or two of erosion at
    /// 8 m), the next ones load it.
    #[arg(long)]
    island: Option<u64>,
    /// The island's world description (#211, D-053): `assets/worlds/island.toml` unless given.
    /// The island flags below override it, and the log names each.
    #[arg(long)]
    world: Option<PathBuf>,
    /// Print the island's world, the file with the flags applied, as TOML, and exit.
    #[arg(long)]
    print_world: bool,
    /// Metres between the island's samples (8: 2049², 8.4 M triangles; 4: the 4097² target).
    #[arg(long)]
    island_spacing: Option<f64>,
    /// Metres between the island's drawn samples (#106): with less than the field's spacing,
    /// the ground is drawn on the field's cubic carved by the rivers' channels (2: 8 193²
    /// samples, 143 M triangles with the amplification's detail) rather than on the field's
    /// cells (8); the channels' and shores' cells stay at a metre.
    #[arg(long)]
    island_drawn: Option<f64>,
    /// How much of the amplification's detail the ground drawn finer than the field takes
    /// (#106, `forge_procgen::amplify` at each halving of the spacing): 1 all of it away from
    /// the water, 0 none (the field's cubic).
    #[arg(long)]
    island_detail: Option<f32>,
    /// Erosion steps of the island.
    #[arg(long)]
    island_steps: Option<u32>,
    /// The island's prevailing wind, by the compass point it blows from (n, ne, e, se, s,
    /// sw, w, nw): orographic rain, the windward slopes wetter. Without it the rain is flat.
    #[arg(long)]
    island_wind: Option<String>,
    /// How far the island's orographic rain departs from flat (0 flat, 1 the model).
    #[arg(long)]
    island_rain_contrast: Option<f64>,
    /// The catchment, hectares, from which a channel of the island's erosion carries away all
    /// the hillslopes shed into it (#109); 0 lets the diffusion raise every cell.
    #[arg(long)]
    island_channel_ha: Option<f64>,
    /// The island's coastal plain (D-041): the share of its radius inland over which the
    /// uplift stays low (0: the hills rise from the coast).
    #[arg(long)]
    island_plain: Option<f64>,
    /// The uplift on the island's coastal plain, a share of the hills' starting rate.
    #[arg(long)]
    island_plain_uplift: Option<f64>,
    /// How far the coastal plain's width wanders along the coast.
    #[arg(long)]
    island_plain_wander: Option<f64>,
    /// The island's large basins (D-041's scale, #123): how many trunk valleys its uplift is
    /// lowered along, a lake's bowl on each; 0 lifts the dome of before, rivers running out on
    /// every side.
    #[arg(long)]
    island_basins: Option<u32>,
    /// The alluvium's grade on the island (#123): every sample at least this many metres over
    /// the sea per metre of its way down to it, so a large river's lower course falls to its
    /// mouth; 0 leaves the erosion's field (with `--island-basins 0`, the island of before).
    #[arg(long)]
    island_grade: Option<f64>,
    /// The island's rivers sized by D-041's regional curves with this exaggeration `k`: a river
    /// `k · 2.7 (A/km²)^0.37` m wide, `1.5 · 0.3 (A/km²)^0.21` m deep. 0 sizes them by the
    /// catchment's square root (5 m at a square kilometre), as before D-041.
    #[arg(long)]
    river_k: Option<f64>,
    /// Leave the island's rivers in the valleys the erosion cut: no floor for their water, no
    /// bench or floodplain (#116, D-041).
    #[arg(long)]
    no_valleys: bool,
    /// Let the island's steep rivers fall evenly, without their steps and pools (#122, D-041).
    #[arg(long)]
    no_steps: bool,
    /// Size the island's small rivers as its large ones (`--river-k` from the smallest),
    /// instead of brooks of nature's size easing to it by 3 km² of catchment (#123, D-041).
    #[arg(long)]
    no_brooks: bool,
    /// Run the island's rivers into their lakes as they come, without their deltas: no easing
    /// to the lake's level, no widening, no fan on the lake's floor (#120, D-041).
    #[arg(long)]
    no_deltas: bool,
    /// Leave the shallow arms past the lakes' outlets flooded: no sill rising over the lake's
    /// level there, the lake's water not trimmed off them (#120).
    #[arg(long)]
    no_sills: bool,
    /// Run the island's large rivers into the sea in one channel, without the bars of sand their
    /// water splits around in their mouths (#127, D-041).
    #[arg(long)]
    no_bars: bool,
    /// Leave the rivers' beds below their confluences as they were: no deeper scour hole
    /// (#119's polish).
    #[arg(long)]
    no_scour: bool,
    /// Lay no bar of sand along the bank past each confluence (#119's polish).
    #[arg(long)]
    no_confluence_bars: bool,
    /// No distributaries: the large rivers reach the sea in one channel (#127).
    #[arg(long)]
    no_distributaries: bool,
    /// Leave every beach of the island pale sand: no shingle on the headlands and under steep
    /// land (#128).
    #[arg(long)]
    no_beach_types: bool,
    /// Let the grass grow down to the salt water: no sand on the banks beside the sea and the
    /// rivers' tidal reaches over the beach's own top (#199).
    #[arg(long)]
    no_salt: bool,
    /// Leave the island's rock one dark grey: no granite in the hills, no limestone on the low
    /// ground and the sea cliffs, no karst (#129, D-042).
    #[arg(long)]
    no_rock_types: bool,
    /// Strew the island's rocks as before (#130): 300 000 of the city's boulders and rubble,
    /// more on the steeper ground, in one dark grey, instead of fewer stones of the island's own
    /// granite and limestone where rocks gather.
    #[arg(long)]
    no_rock_sites: bool,
    /// Show the twenty props side by side instead of the city.
    #[arg(long)]
    gallery: bool,
    /// With `--lab walk` or `--walker`, the player's walk from the first frame, `X,Z` in m/s
    /// along the ground, in place of the keys (#139, #196).
    #[arg(long, value_delimiter = ',', allow_hyphen_values = true)]
    walk: Option<Vec<f32>>,
    /// With `--island`, the walker on the ground at `X,Z` (the scene's metres) from the first
    /// frame, as Enter puts it under the camera (#196); bare, on the southern beach the camera
    /// starts off. (Negative coordinates as `--walker=-120,40`.)
    #[arg(long, value_delimiter = ',', num_args = 0..)]
    walker: Option<Vec<f32>>,
    /// With `--island`: the walker without the sand round it (#197), the tiles drawing the ground
    /// there, for an A/B of the window's untouched ground against theirs.
    #[arg(long)]
    no_sand_window: bool,
    /// The cloud layer's share of the sky (#145; 0 to 1): fair-weather cumulus by default (the
    /// owner's choice, 2026-10-03), 0 for none.
    #[arg(long, default_value_t = 0.45)]
    clouds: f32,
    /// Instances placed over the terrain: 1 000 000 by default over the city (the city takes
    /// about 12 k, the hills the rest), 300 000 rocks on the island's land.
    #[arg(long)]
    instances: Option<u32>,
    /// Stream the city's cluster pages through a pool of this many MiB (0: every page
    /// resident, read once at start).
    #[arg(long, default_value_t = 512)]
    stream_pool: u32,
    /// Most MiB of cluster pages uploaded per frame while streaming.
    #[arg(long, default_value_t = 8)]
    stream_upload: u32,
    /// Fly a loop at 300 m/s, 140 m up, over the city's edge and the hills (1.4 km from the
    /// centre, 29 s a lap, in real time).
    #[arg(long)]
    fly: bool,
    /// Advance the flight by 1/60 s a frame instead of the frame's time (reproducible
    /// captures; with `--vsync` at 60 Hz, still 300 m/s).
    #[arg(long)]
    pub fixed_step: bool,
    /// With `--fixed-step`, the rate the day, the exposure and the water advance at, steps a
    /// second (60): a high rate reproduces what a fast frame rate does in a scripted run.
    #[arg(long, default_value_t = 60.0)]
    step_hz: f32,
    /// The sun's elevation over the horizon, degrees (63.4 over the city, the renderer's default
    /// sun; 30 over the island, where a high sun flattens the relief). A scene that gives its own
    /// sun (its look's `sun`) keeps it.
    #[arg(long)]
    sun_elevation: Option<f32>,
    /// Draw without the sun's ray-traced shadows (J toggles them; devices without ray queries
    /// have none).
    #[arg(long)]
    pub no_shadows: bool,
    /// Opacity micromaps for the rays' cut-out triangles (#333) where the device has them: the
    /// rays skip the clear parts of leaf cards and take their solid ones without the query loop's
    /// alpha test, for the same picture (city-plan always has them). `FORGE_OMM` overrides it (0
    /// off, 1 on).
    #[arg(long)]
    pub omm: bool,
    /// Light the shaded sides with space's constant fill instead of the sky's irradiance (I
    /// toggles it).
    #[arg(long)]
    no_sky_light: bool,
    /// Leave the sky's light unoccluded: no ambient occlusion (N toggles it).
    #[arg(long)]
    no_ao: bool,
    /// How far an occluder reaches for the ambient occlusion, metres.
    #[arg(long, default_value_t = 1.5)]
    ao_radius: f32,
    /// Light the shaded sides with the open sky's irradiance, without the probes' light: the
    /// sky the streets' buildings leave and the light bouncing off the city (P toggles them;
    /// devices without ray queries have none).
    #[arg(long)]
    no_probes: bool,
    /// The probes without the scene's rooms (D-068): every probe lights every surface, as before
    /// the regions (their A/B; #291).
    #[arg(long)]
    pub no_regions: bool,
    /// Rays per probe and frame (64 to 256): 128, and 256 in the models lab's rooms,
    /// whose probes, lit through a few openings and seen at an indoor exposure, shimmered with
    /// 128 (#171: 7.5 % of a still view's pixels changed over the jitter's cycle, 2.6 % with
    /// 256, as many as with no probes at all).
    #[arg(long)]
    probe_rays: Option<u32>,
    /// Probe cascades, each twice as coarse as the one before (1 to 6): 5, and 6 in the
    /// village (its finest 1 m apart).
    #[arg(long)]
    probe_cascades: Option<u32>,
    /// The finest probe cascade's spacing in metres, the next ones twice as far each: 4,
    /// `ROOM_PROBE_SPACING` in the models lab's rooms, 1 in the village.
    #[arg(long)]
    probe_spacing: Option<f32>,
    /// The open sky's share a far room without its own probes takes (#321,
    /// `ProbeParams::far_room_sky`, 0.06 by default): its daylight factor.
    #[arg(long)]
    probe_far_sky: Option<f32>,
    /// The far rooms' daylight (#356, `ProbeParams::far_room_daylight`): a room with windows
    /// beyond the room grids takes its windows' share of the open sky, this factor times their
    /// daylight over its surfaces, following the hour. 0: the fixed share (`--probe-far-sky`).
    #[arg(long)]
    probe_far_daylight: Option<f32>,
    /// The far rooms' lamps (#363, `ProbeParams::far_room_lamps`), `BOUNCE[,UNLIT]`: with the far
    /// rooms' daylight, a room with windows beyond the room grids takes its lamps' light round its
    /// walls, their lumens over its surfaces times BOUNCE, and times UNLIT (0 if left out) for the
    /// share of each the frame does not light. 0: none.
    #[arg(long, value_delimiter = ',')]
    probe_far_lamps: Option<Vec<f32>>,
    /// Where a surface's point is looked up among the probes, off it: `N,V`, the shares of its
    /// normal and of the way to the viewer (`ProbeParams::sample_bias`, 0.2,0.8 by default; #351
    /// tests 1,0, a point that stays put as the camera moves).
    #[arg(long, value_delimiter = ',')]
    probe_bias: Option<Vec<f32>>,
    /// Probes per cascade along x, y (up) and z, `X,Y,Z`, each even (`ProbeParams::counts`,
    /// 24,12,24 by default): wider cascades reach farther from the camera (#353 weighs it).
    #[arg(long, value_delimiter = ',')]
    probe_counts: Option<Vec<u32>>,
    /// The finest cascade's own probes along x, y and z, `X,Y,Z` (`ProbeParams::finest_counts`):
    /// it alone reaches farther, a long room kept in the room-sized cascade (#353).
    #[arg(long, value_delimiter = ',')]
    probe_finest: Option<Vec<u32>>,
    /// The room grids' reach (D-078, `RoomGridParams::radius`): the scene's rooms within RADIUS
    /// metres of the camera get one (the scene's `Look::probe_room_grids`, else 20), as far as the
    /// pool allows. On wherever the scene gives rooms; `--probe-rooms` alone is kept so older
    /// commands run.
    #[arg(long, num_args = 0..=1, default_missing_value = "20")]
    probe_rooms: Option<f32>,
    /// No room grids (D-078): every room lit by the cascades, as before 2026-10-23.
    #[arg(long, conflicts_with = "probe_rooms")]
    no_probe_rooms: bool,
    /// The room grids' probes at most `ACROSS,UP` metres apart (`RoomGridParams::spacing` and
    /// `height_spacing`), a hall's farther (`--probe-room-region`).
    #[arg(long, value_delimiter = ',')]
    probe_room_spacing: Option<Vec<f32>>,
    /// Rays a room grid's probe traces a frame (`RoomGridParams::rays`, the cascades' by default).
    #[arg(long)]
    probe_room_rays: Option<u32>,
    /// The room grids' pool, in probes (`RoomGridParams::probes`, the scene's or 4,096): in a
    /// street of houses it sets how far the grids reach.
    #[arg(long)]
    probe_room_pool: Option<u32>,
    /// Probes a region's room grids take at most (`RoomGridParams::region_probes`, the scene's or
    /// 1,024): a hall's probes stand farther apart.
    #[arg(long)]
    probe_room_region: Option<u32>,
    /// Draw the island without its water (issue #105, D-038): the stand-in sea's opaque plane,
    /// and the rivers and lakes painted into the ground's layers.
    #[arg(long)]
    no_water: bool,
    /// The island's water, drawn by default since 2026-10-01: kept so older commands run.
    #[arg(long = "water", hide = true, conflicts_with = "no_water")]
    legacy_water: bool,
    /// Light the sea floor without the waves' caustics (#108).
    #[arg(long)]
    no_caustics: bool,
    /// The sea's water, by name (#108's sheet, `SeaWater::NAMED`): teal (the default), clear,
    /// blue, clear-blue, turquoise or ocean.
    #[arg(long, default_value = "teal", value_parser = parse_sea_water)]
    sea_water: forge_render::SeaWater,
    /// Moving geometry (#79): this many barrels drifting down the island's largest rivers,
    /// their transforms written every frame. None by default, so the reference captures stay
    /// put.
    #[arg(long, default_value_t = 0)]
    movers: u32,
    /// Draw the movers with the camera's motion vectors alone, not their own (#79's A/B: TAA
    /// then smears them).
    #[arg(long)]
    no_mover_motion: bool,
    /// Leave the rivers' flow undisturbed by the movers (#107's A/B).
    #[arg(long)]
    no_floaters: bool,
    /// No waves from the movers in the lakes and the sea (#107's A/B for the wakes).
    #[arg(long)]
    no_wakes: bool,
    /// Light the scene by the clear sky even under clouds (#163's A/B).
    #[arg(long)]
    no_cloud_light: bool,
    /// Draw the flood's columns themselves, not the GPU's finer layer that shadows them (#162's
    /// A/B).
    #[arg(long)]
    no_gpu_water: bool,
    /// The GPU's layer: fine cells along a column's side (#162).
    #[arg(long, default_value_t = 4)]
    gpu_water_ratio: u32,
    /// The GPU's layer: its steps a tick of the columns'.
    #[arg(long, default_value_t = 2)]
    gpu_water_substeps: u32,
    /// The GPU's layer: the share of its gap to the columns it closes a frame.
    #[arg(long, default_value_t = 0.25)]
    gpu_water_rate: f32,
    /// No spray where the water splashes: the steps' falls, a barrel dropped into a lake, the
    /// towed barrel's bow (#107's A/B for the splashes).
    #[arg(long)]
    no_splashes: bool,
    /// No particles (D-064): the scene's smoke, dust and embers.
    #[arg(long)]
    no_particles: bool,
    /// No clear glass over the rooms (D-065's part 4): the windows whose rooms are built show
    /// those rooms without a pane, its reflection or a far room's glow.
    #[arg(long)]
    no_glass: bool,
    /// No lamps (D-065): the scene's lamps light nothing, their globes still glow (the A/B for
    /// their light).
    #[arg(long)]
    pub no_lamps: bool,
    /// The lamps' shadow rays traced in the resolve, each pixel's own, as before their penumbra
    /// filter (D-065: the filter's A/B).
    #[arg(long)]
    no_lamp_filter: bool,
    /// The probes' rays through the plants' leaf cards, not their crowns' opaque proxies (#297's
    /// A/B; the city plan's forest).
    #[arg(long)]
    pub leaf_probes: bool,
    /// No decals (D-074): the city plan's walls without the grime at their feet and its paving
    /// without its stains (the decals' A/B, for their look and their cost in the resolve).
    #[arg(long)]
    pub no_decals: bool,
    /// The share of its baked shade each balcony's railing lays on the wall behind it (D-117's
    /// second step, #442: an occlusion decal behind each balcony of the city plan's kit, where no
    /// ray brings the near light); the kit's own by default, 0 none.
    #[arg(long)]
    pub railing_shade: Option<f32>,
    /// No fog (D-099): the scene's fog volumes left out (the fog's A/B).
    #[arg(long)]
    pub no_fog: bool,
    /// The probes' light (the sky's and the scene's bounce, glowing surfaces' included) in the fog
    /// (D-099, `FogParams::ambient`) times this, over the scene's own shares: 1 as the scene sets
    /// it, 0 none (its A/B).
    #[arg(long, default_value_t = 1.0)]
    pub fog_ambient: f32,
    /// The lamps' shadows in the fog (D-099's option, `FogParams::lamp_shadows`): at each froxel,
    /// a shadow ray to each of its strongest lamps, up to this many (at most 4); 0 none.
    #[arg(long, default_value_t = 0)]
    pub fog_lamp_shadows: u32,
    /// Each froxel of the fog at its middle alone, without its history of jittered samples (D-099's
    /// amendment, `FogParams::history`: its A/B).
    #[arg(long)]
    pub no_fog_history: bool,
    /// Every froxel of the fog lit, those behind every surface in view too (the A/B of
    /// `FogParams::cull`).
    #[arg(long)]
    pub no_fog_cull: bool,
    /// The particles drawn into the frame DLSS upscales, as before, not into a layer laid over
    /// its frame (the A/B of `Particles::composite_after_upscale`).
    #[arg(long)]
    pub particles_before_dlss: bool,
    /// No street lamps beyond the frame's set (#284): their pools go dark past the nearest
    /// lamps the frame lights with shadow rays, as before (the far lamps' A/B).
    #[arg(long)]
    pub no_far_lamps: bool,
    /// The lamps by ReSTIR DI, NVIDIA's RTXDI, its light denoised by REBLUR where NRD is, in place
    /// of the light lists' filtered shadows: every lamp, or with `--lamp-restir-near` those past
    /// the nearest (D-065, #372). Needs RTXDI's headers in `rtxdi-sdk/` and ray queries; with
    /// `--all-lamps` it takes every lamp that is on, without it those whose light reaches within
    /// 50 m of the camera.
    #[arg(long)]
    lamp_restir: bool,
    /// With `--lamp-restir`, the light lists light this many of the nearest lamps and ReSTIR DI
    /// the rest, denoised (#372): the near light smooth, the far light's noise dim. With
    /// `--all-lamps`, or ReSTIR has only those reaching within 50 m past them. At least 1.
    #[arg(long, requires = "lamp_restir", value_parser = clap::value_parser!(u32).range(1..u32::MAX as i64))]
    lamp_restir_near: Option<u32>,
    /// The street lamps by ReSTIR DI, every one however far, beside the light lists' houses' lamps
    /// (D-065, the owner's option 2 of 2026-10-18). Not yet the default: without a denoiser its
    /// light sparkles (a still camera's frames 10 apart differ on 1 % of a lit street's pixels
    /// under DLAA, the light lists' on 0.003 %). Needs RTXDI's headers in `rtxdi-sdk/`.
    #[arg(long)]
    street_restir: bool,
    /// Every lamp that is on, however far, in place of those whose light reaches within 50 m of
    /// the camera (D-065's comparison: ReSTIR DI takes them all; the light lists too, for the A/B).
    #[arg(long)]
    all_lamps: bool,
    /// Draw the spray, the particles and the tank's water without their reactive mask, so FSR
    /// keeps its history there (the mask's A/B, #107). DLSS takes no mask (#360).
    #[arg(long, hide = true)]
    no_reactive: bool,
    /// No rings where the splashes' drops land on still water (#107's A/B for them).
    #[arg(long)]
    no_drop_rings: bool,
    /// Holds the waves still at this many seconds (the shimmer's measure: what changes
    /// between frames of a still camera is then the aliasing alone).
    #[arg(long)]
    sea_time: Option<f64>,
    /// A settled probe updates every this many frames, on its turn (1 to 8; issue #103). The
    /// city's default is 1, every probe every frame: at 2 (#103's 0.2 ms) a probe's update
    /// stepped a facade's light as people passed, the "shadow recalculation" the owner saw
    /// standing still (2026-10-16: 1.2 % of a view's pixels between two frames, 0.4 % at 1).
    #[arg(long, default_value_t = 1)]
    probe_cadence: u32,
    /// Show the diffuse light alone, on white surfaces, instead of the shading: the probes'
    /// (the open sky's with `--no-probes`); U toggles it.
    #[arg(long)]
    show_gi: bool,
    /// Move the probes' cascades away from the camera at this velocity (m/s, the scene's x and
    /// z; a frame's step at a time with `--fixed-step`): they scroll as a walk would scroll them
    /// while the view keeps still, so whatever the image does then is the probes' doing (the
    /// flashes of a cascade's new probes, measured with `--show-gi`). A third value stops them
    /// after that many seconds, where they then stay: a room lit by the coarser cascades alone.
    #[arg(long, value_delimiter = ',', allow_hyphen_values = true)]
    probe_drift: Option<Vec<f32>>,
    /// With the probes' regions (the village's houses, D-068): tint each surface by the region
    /// whose probes light it, red where none of its region's probes stood near.
    #[arg(long)]
    show_regions: bool,
    /// The trees' ladder (D-075, #302): the city plan's plants cross from their leaf cards to
    /// their crowns' closed shells, dithered, as the shells' lumps drop under this many output
    /// pixels across. On by default since 2026-10-25 (the owner), at 9: at 6 the cards met a far
    /// wood a pixel or two each and it went see-through. 0 turns it off, the cards drawn all the
    /// way ([`Args::tree_ladder`]).
    #[arg(long, num_args = 0..=1, default_value = "9", default_missing_value = "9")]
    pub tree_ladder: Option<f32>,
    /// With `--tree-ladder`: tint the shells blue (a crossing tree shows both, dithered).
    #[arg(long)]
    show_ladder: bool,
    /// With `--tree-ladder`: the distance from the camera, metres, from which the shadow rays
    /// meet the plants' opaque shadow proxies in place of their leaf cards (D-075 step 3; 60 by
    /// default, 0 never).
    #[arg(long)]
    pub far_shadows: Option<f32>,
    /// With the far shadows: each plant's crown as an opaque proxy for their rays (D-075 step 3),
    /// not as a volume of leaves (D-114), to compare.
    #[arg(long)]
    pub crown_proxies: bool,
    /// Grass near the camera (#300, D-075): blades drawn into the visibility buffer within this
    /// many metres (the flag alone: 50) where the scenario has a grass map (the city plan's
    /// gardens and parks).
    #[arg(long, num_args = 0..=1, default_missing_value = "50")]
    pub grass: Option<f32>,
    /// With `--grass`: the wind's strength over it, the tips' lean as a share of their height
    /// (a light breeze, 0.15, by default; 0 still air).
    #[arg(long, default_value_t = 0.15)]
    pub grass_wind: f32,
    /// With the trees' ladder: the far plants as impostors (D-075 step 4, #302): each plant's
    /// crown shells fade once its sphere stands under this many output pixels across, and its
    /// impostor takes the pixels they leave. On by default at 40 since 2026-10-25 (the owner);
    /// 0 turns them off ([`Args::impostors`]). The impostors are baked before the run's first
    /// frame (or read from the derived cache).
    #[arg(long, num_args = 0..=1, default_value = "40", default_missing_value = "40")]
    pub impostors: Option<f32>,
    /// Bake the scenario's trees' impostors (D-075 step 4, #302) before the run, each one's
    /// atlases written as PNG images to this directory (`<species>-albedo.png`,
    /// `<species>-normal.png`).
    #[arg(long)]
    pub impostor_bake: Option<std::path::PathBuf>,
    /// Show the ambient occlusion in grey instead of the shading (V toggles it).
    #[arg(long)]
    show_ao: bool,
    /// Draw without the sky's reflection in glass and at grazing angles (F toggles it).
    #[arg(long)]
    no_reflections: bool,
    /// Reflect only the sky in the glass and the water, without the mirror rays against the
    /// scene (Y toggles them; devices without ray queries have none).
    #[arg(long)]
    no_ray_reflections: bool,
    /// Leave each frame's mirror ray to TAA alone, without the reflections' history (#176,
    /// D-050): to compare with.
    #[arg(long)]
    no_reflection_history: bool,
    /// A reflection cube (D-108), given by hand: its centre and half-sizes in the world frame,
    /// `x,y,z,hx,hy,hz`, as often as wanted. A scene's rooms are given one each besides.
    #[arg(long = "reflection-cube")]
    reflection_cube: Vec<String>,
    /// Hard sun shadows: one ray to the sun's centre instead of its disc (Z toggles them).
    #[arg(long)]
    hard_shadows: bool,
    /// The sun's apparent radius for the soft shadows, in degrees (D-049). Where a denoiser
    /// smooths them, 1° by default: softer than the real sun's 0.27°, for art's sake. Without
    /// one, the real sun's. The Moon's shadows at night scale with it.
    #[arg(long)]
    sun_size: Option<f32>,
    /// The denoiser of the sun's soft shadows (D-049): NVIDIA's SIGMA, where NRD is in
    /// `nrd-sdk/bin` (#172), else AMD's FidelityFX (#173), the default without NRD. The console's
    /// r.shadows.denoiser sets SIGMA, FFX or none at run time.
    #[arg(long, value_enum)]
    shadow_denoiser: Option<ShadowDenoiserArg>,
    /// Keep the resolve's own shadow ray, no denoiser (#172): the soft shadows as before, at the
    /// real sun's size unless `--sun-size` says otherwise.
    #[arg(long)]
    no_shadow_denoiser: bool,
    /// The sun's shadow from 256 rays a pixel and frame, without a denoiser: the reference the
    /// denoisers are judged by (#172), at their sun size. Slow: a development view.
    #[arg(long)]
    shadow_reference: bool,
    /// A day over the city: the sun rises in the east, crosses the south and sets in the west in
    /// this many seconds, and the exposure follows it (issue #57); then the night as long, under
    /// the Moon and the stars (D-046, issue #164), and again.
    #[arg(long)]
    pub day: Option<f32>,
    /// The sun held where `--day` has it this far through the cycle (0 sunrise, 0.5 noon, 1
    /// sunset, 1.5 midnight), the exposure metered from the scene as `--day`'s.
    #[arg(long, conflicts_with = "day")]
    pub time_of_day: Option<f32>,
    /// The Moon's age with `--day` and `--time-of-day`, in lunations: 0 new, 0.25 first
    /// quarter, 0.5 full (D-046; default 0.4, a waxing gibbous).
    #[arg(long)]
    pub moon_age: Option<f32>,
    /// The Moon's light as a soft unshadowed fill in the sky's light, instead of a key light
    /// with traced shadows like the sun's (D-046's other answer, to compare).
    #[arg(long)]
    moon_fill: bool,
    /// No light from the Moon, the night's units kept: for comparisons with references lit by
    /// their own lights alone (Falcor's night, D-083, #372).
    #[arg(long)]
    moonless: bool,
    /// How much brighter than their physical luminance the night's stars and Milky Way are
    /// drawn (default 16: as a dark-adapted eye sees them rather than a camera).
    #[arg(long)]
    star_gain: Option<f32>,
    /// How many stops under what the eye would adapt to the night is shown (D-046, film's
    /// night): 2 by default, which leaves the moonlit land about 4 stops under its day's
    /// brightness, the scene metered on its brighter half (the sky and the clouds).
    #[arg(long, default_value_t = 2.0)]
    night_stops: f32,
    /// No Purkinje shift at night (the colours kept as the cones see them), to compare.
    #[arg(long)]
    no_purkinje: bool,
    /// The real sky at night (D-046): the Yale Bright Star Catalogue's stars and the Moon's
    /// albedo map, in place of the procedural stars and a plain Moon. `.` switches it.
    #[arg(long)]
    real_sky: bool,
    /// The camera's vertical field of view, degrees (70 by default): narrow for a telephoto
    /// look at the Moon.
    #[arg(long)]
    fov: Option<f32>,
    /// The island's golden shot of this name (`island --shot NAME`; the log lists them): its view
    /// and its time of day, unless `--view` or `--time-of-day` is given.
    #[arg(long)]
    shot: Option<String>,
    /// Fly the island's tour: up a steep valley to a lake, over the hills to the largest mouth
    /// and out to sea, resting at each shot (`island --tour`).
    #[arg(long, conflicts_with_all = ["fly", "orbit"])]
    tour: bool,
    /// Glide straight ahead from the start view at this many metres per second (a frame at a
    /// time with `--fixed-step`): a steady approach for measuring LOD pops (#131).
    #[arg(long, conflicts_with_all = ["fly", "orbit", "tour"])]
    dolly: Option<f32>,
    /// Slide sideways from the start view at this many metres per second, to the right (a frame at a
    /// time with `--fixed-step`): every edge moves across the screen and TAA resamples its history
    /// each frame, for measuring sharpness in motion (#159).
    #[arg(long, conflicts_with_all = ["fly", "orbit", "tour", "dolly"])]
    pan: Option<f32>,
    /// Turn from the start view at this many degrees a second, to the right (a frame at a time
    /// with `--fixed-step`): the image's middle moves sideways by the same few pixels each frame
    /// whatever its depth, so a frame shifted back (`imgdiff --shift`) shows what flickers, for
    /// measuring shimmer in motion.
    #[arg(long, conflicts_with_all = ["fly", "orbit", "tour", "dolly", "pan"])]
    yaw_rate: Option<f32>,
    /// Bloom strength, the share of the shown image that is bloom (0 for none; B toggles it).
    #[arg(long, default_value_t = 0.04)]
    bloom: f32,
    /// Draw without anti-aliasing (no jitter, no DLAA or FSR): the raw frame, aliased (as
    /// `--set r.aa=off`).
    #[arg(long)]
    no_taa: bool,
    /// AMD's FSR through its signed DLLs (FSR SDK 2.4.0, `docs/research/fsr4-vulkan.md`) in
    /// place of Forge's FSR 3.1 under `r.aa fsr`, on any GPU: `auto` wherever the system has them
    /// (FSR 4 where they offer it, else their own FSR 3.1), `on` the same with a warning where it
    /// hasn't, `off` never. The DLLs from `FORGE_FFX_DIR`, else beside the executable, else
    /// `fsr-sdk/Kits/FidelityFX/signedbin`.
    #[arg(long, value_enum, default_value_t = FsrAmd::Auto)]
    fsr_amd: FsrAmd,
    /// What the props' textures keep: full (colour and relief), flat (colour alone) or none
    /// (plain colours), to compare.
    #[arg(long, value_enum, default_value_t = TextureMode::Full)]
    textures: TextureMode,
    /// The rock, concrete and brick rows without the relief of their height maps (D-107, on by
    /// default since 2026-11-11; `r.pom` turns it off at run time too).
    #[arg(long)]
    no_pom_sets: bool,
    /// Kept for the scripts of before 2026-11-11, when the relief was off by default: it changes
    /// nothing.
    #[arg(long, hide = true)]
    pom_sets: bool,
    /// Let the tank's water bend the scene as drawn, aliased, rather than anti-aliased by an FSR
    /// of its own (#156: the A/B of that anti-aliasing).
    #[arg(long)]
    no_behind_aa: bool,
    /// Anti-alias with NVIDIA's DLAA (DLSS at the window's own resolution), the default of every
    /// run where it runs, scripted ones included (D-070: the Streamline SDK in `streamline-sdk/`
    /// and an RTX GPU). Kept for the scripts that still name it.
    #[arg(long, conflicts_with_all = ["no_taa", "no_dlaa"])]
    dlaa: bool,
    /// Anti-alias with FSR even where DLAA runs (as `--set r.aa=fsr`).
    #[arg(long)]
    no_dlaa: bool,
    /// Window width in pixels (the render size).
    #[arg(long, default_value_t = 1600)]
    width: u32,
    /// Window height in pixels.
    #[arg(long, default_value_t = 900)]
    height: u32,
}

impl Args {
    /// Whether the island draws its water: its sea, rivers and lakes (unless `--no-water`;
    /// `--water`, the old opt-in, asks for the default).
    pub fn water(&self) -> bool {
        self.legacy_water || !self.no_water
    }

    /// The trees' ladder's crossing, pixels (`--tree-ladder`, on by default): `None` at 0.
    pub fn tree_ladder(&self) -> Option<f32> {
        self.tree_ladder.filter(|&px| px > 0.0)
    }

    /// The impostors' fade, pixels (`--impostors`, on by default with the ladder): `None` at 0
    /// or without the ladder.
    pub fn impostors(&self) -> Option<f32> {
        self.tree_ladder()
            .and(self.impostors.filter(|&px| px > 0.0))
    }
}

/// Where a prop stands in the gallery: its name, the centre and radius of its bounds.
struct Placed {
    name: String,
    center: Vec3,
    radius: f32,
}

struct Gallery {
    args: Args,
    renderer: MeshletRenderer,
    /// Anti-aliasing: jittered frames into a history, resolved through the tone curve.
    taa: Taa,
    /// Bloom before the tone curve (issue #44), on while `bloom_on`.
    bloom: Bloom,
    bloom_on: bool,
    /// The Earth's atmosphere the city stands in, and the sky seen from the ground (issue #43).
    atmosphere: Atmosphere,
    sky: GroundSky,
    /// The cloud layer (#145, `--clouds`), and last frame's view-projection it reprojects by.
    clouds: Option<Clouds>,
    clouds_previous: Mat4,
    /// In `--lab space`, the sky of space in place of the ground's.
    space: Option<SpaceSky>,
    /// In `--lab tank`, the GPU liquid (#156), and per frame slot the lab's tick its statistics
    /// were asked at.
    liquid: Option<forge_render::Liquid>,
    /// The FSR of the scene behind the tank's water (#156, D-070), its own history.
    behind_aa: Option<forge_render::FsrUpscaler>,
    /// `FORGE_HASH_IMAGES=1`: per-frame image hashes in the log (#161).
    hasher: Option<forge_render::debug_hash::ImageHasher>,
    /// The GPU's finer layer over the flood's columns (#162), made at the first frame that has
    /// them, and the columns' tick it last followed.
    shallow: Option<forge_render::ShallowLayer>,
    shallow_tick: Option<u64>,
    liquid_asked: [Option<u64>; forge_gpu::FRAMES_IN_FLIGHT],
    /// The lab's tick at which the liquid's next line is due.
    liquid_next_log: u64,
    /// Enter was pressed: the liquid starts over at the next frame.
    liquid_reset: bool,
    /// What the liquid's drawing shows: as it looks (1), its speed view (2), its landing view (3).
    liquid_mode: forge_render::LiquidMode,
    /// DLSS where it runs (D-045), while `dlaa_on`: DLAA at the output's size (`r.aa dlaa`), or
    /// rendering smaller in `dlss_mode` (`r.aa dlss`, `r.dlss.mode`, #377).
    dlaa: Option<forge_render::DlssUpscaler>,
    dlaa_on: bool,
    dlss_mode: forge_render::DlssMode,
    /// AMD's FSR 3.1 (D-070) wherever DLAA does not run, while `fsr_on` (`r.aa fsr`), in
    /// `fsr_mode`: its anti-aliasing at the output's size, or rendering smaller
    /// (`r.fsr.mode`, #377); made at the start, or when the console first asks for it.
    fsr: Option<forge_render::FsrUpscaler>,
    fsr_on: bool,
    fsr_mode: forge_render::FsrMode,
    /// The scene's size: the window's, or the upscaler's input size in its modes (#377).
    render_extent: forge_gpu::vk::Extent2D,
    /// Pixels `scene.what` or `--what` asked about (#409), as fractions of the picture: asked of
    /// the renderer by the next frame.
    what_asked: Option<Vec<Vec2>>,
    /// Where `scene.what` last looked, and when: marked on the picture for two seconds.
    what_mark: Option<(Vec2, Instant)>,
    /// The camera the last pixels were asked under: its place, where it looked and its vertical
    /// field of view, for the answers' points (the answers come frames later).
    what_camera: (Vec3, Vec3, f32),
    /// The textures' bias `r.texture.lod_bias` asks for, and the upscaler's own added to it
    /// (log2 of the render's width over the output's, 0 at the output's size).
    texture_bias: f32,
    upscale_bias: f32,
    /// AMD's FSR through its DLLs (`--fsr-amd`), which takes `fsr`'s place while `fsr_on`:
    /// looked for once, with the first FSR (at the start or from the console), and dropped for
    /// good if the DLLs refuse a frame.
    ffx: Option<forge_render::FfxUpscaler>,
    ffx_tried: bool,
    /// The display pass: DLAA's or FSR's image, or the frame as drawn with the anti-aliasing
    /// off, through the tone curve with bloom.
    display: forge_render::Display,
    /// The denoisers of the sun's soft shadows (D-049): NVIDIA's SIGMA where NRD's library is in
    /// `nrd-sdk/bin` (#172), then AMD's FidelityFX (#173); `sun_shadow_on` the one on (`r.shadows.denoiser`), or
    /// none.
    sun_shadows: Vec<forge_render::SunShadowDenoiser>,
    sun_shadow_on: Option<usize>,
    /// D-088's diffuse bounce denoiser (NVIDIA's REBLUR), loaded the first time `r.gi.trace` asks
    /// for it; `diffuse_tried` once it was (without NRD the bounce is read as traced), and
    /// `diffuse_was_on` whether it denoised the last frame (its history starts over when not).
    diffuse_denoiser: Option<forge_render::DiffuseDenoiser>,
    diffuse_tried: bool,
    diffuse_was_on: bool,
    /// ReSTIR's light denoised, diffuse and highlight (#372): its own REBLUR, loaded the first
    /// frame ReSTIR lights every lamp (`--lamp-restir`); `lamp_denoiser_tried` once it was
    /// (without NRD the resolve reads each pixel's sample), `lamp_denoised` whether it denoised
    /// the last frame.
    lamp_denoiser: Option<forge_render::LampDenoiser>,
    lamp_denoiser_tried: bool,
    lamp_denoised: bool,
    /// D-088's surface cache under the bounce (`r.gi.cache`, `cache_mode`): the port made the
    /// first time it is asked for where the device has ray queries, NVIDIA's SHaRC where
    /// [`forge_render::Sharc::available`] too; `cache_was_on` and `sharc_was_on` whether each lit
    /// the last frame (its entries start over when not).
    surface_cache: Option<forge_render::SurfaceCache>,
    cache_mode: usize,
    cache_tried: bool,
    cache_was_on: bool,
    sharc: Option<forge_render::Sharc>,
    sharc_tried: bool,
    sharc_was_on: bool,
    /// NVIDIA's NRC in SHaRC's place (`r.gi.cache nrc`, D-088's trial), made the first time it is
    /// asked for where [`forge_render::NrcCache::available`]; `nrc_was_on` as `sharc_was_on`.
    nrc: Option<forge_render::NrcCache>,
    nrc_tried: bool,
    nrc_was_on: bool,
    /// NRC refused a frame: dropped before the next, not tried again.
    nrc_failed: bool,
    /// The most metres ahead along the view the finest probe cascade stands (`r.gi.probe_ahead`,
    /// D-088); 0 round the camera. `probe_focus` the distance it stands at, as far as the view
    /// reaches (`view_reach`), moved in steps of PROBE_FOCUS_STEP.
    probe_ahead: f32,
    probe_focus: f32,
    view_reach: forge_render::ViewReach,
    /// The mirror rays' history (#176, D-050): the glass's reflections settled before TAA.
    reflection_history: forge_render::ReflectionHistory,
    /// The near light from the screen (D-108, step 4), made when first wanted.
    screen_gi: Option<forge_render::screen_gi::ScreenGi>,
    /// Whether it is wanted (`r.gi.screen`): where there are no rays.
    screen_gi_on: bool,
    /// Its settings.
    screen_gi_settings: forge_render::screen_gi::ScreenGiSettings,
    /// The frame's size it is to be made for.
    screen_gi_extent: forge_gpu::vk::Extent2D,
    /// Whether the near light was drawn last frame.
    screen_gi_drawn: bool,
    /// Its images could not be made: not tried again.
    screen_gi_failed: bool,
    /// The light from the heights seen from above (D-108 step 6, `r.gi.heights`) could not be
    /// made: not tried again.
    height_light_failed: bool,
    /// The cubes misses read (D-108), which the screen's reflections are given when first on.
    cube_volumes: Vec<forge_render::reflection_cubes::CubeVolume>,
    /// Whether the renderer has them.
    cubes_given: bool,
    /// The mirrors' motion vectors moved towards their reflections (`r.reflections.motion`): DLSS
    /// follows a mirror's surface, and moving sideways it dragged the water's reflections at the
    /// surface's speed (the owner, 2026-10-28).
    reflection_motion: bool,
    /// The shadows' sun over the real one's size (D-049: softer where a denoiser smooths them;
    /// an environment map's photograph's, D-084; `--sun-size`); the Moon's at night scales with
    /// it.
    sun_scale: f32,
    /// The shaded sides lit by the sky's irradiance (issue #47); else the old constant fill.
    sky_light: bool,
    /// The sky's light on surfaces times this (`Look::sky_light`).
    sky_light_share: f32,
    /// And how far it goes towards white (`Look::sky_white`).
    sky_light_white: f32,
    /// Ambient occlusion of the sky's light (issue #48), on while `ao_on`.
    gtao: Gtao,
    ao_on: bool,
    /// `r.ao.ignore_nearer`: what the occlusion leaves out near the camera, metres (#337).
    ao_ignore_nearer: f32,
    /// `r.ao.thin`: the occlusion's thin occluder compensation ([`AO_THIN`]).
    ao_thin: f32,
    /// `r.ao.thin_materials`: the occlusion leaves the thin occluders' pixels out (D-117).
    ao_thin_materials: bool,
    /// `r.ao.contact`: how far the occlusion reaches under D-088's bounce, metres.
    ao_contact: f32,
    /// Diffuse light from probes (issue #53), on while `probes_on`; `probes_live` while they
    /// were updated every frame (else they start over).
    probes: Option<Probes>,
    /// `FORGE_REGION_SETS=toggle` (#338's check): the first region set and its volumes, removed
    /// at frame 100 and added again at 150.
    region_check: Option<(forge_render::RegionSetId, Vec<forge_render::RegionVolume>)>,
    /// The scene's rooms (D-068), scene frame: the camera in one, the automatic exposure adapts
    /// fully (`AutoExposure::indoors`).
    exposure_rooms: Vec<forge_render::RegionVolume>,
    probes_on: bool,
    probes_live: bool,
    /// The probe debug view's mode (`r.show.probes`, [`forge_render::Probes::set_debug`]).
    probe_debug: u32,
    /// The island's sea (issue #105): the GPU's cascades and the CPU's spectra they came
    /// from (the start-up check), the seconds of waves played, and the time the last
    /// submitted frame's waves were at.
    water: Option<(WaterCascades, WaterSurface, Vec<Ocean>)>,
    sea_time: f64,
    sea_time_submitted: f32,
    /// `--movers` (#79): the barrels drifting down the island's rivers, on the sea's clock.
    barrels: Option<Barrels>,
    /// The island's walker, while one walks (#196): Enter puts it on the ground under the camera.
    walker: Option<island_walk::Walker>,
    /// The island's sand round the walker (#197).
    sand: Option<island_sand::SandWindow>,
    /// A demo's own scene, built (#216): the physics lab's (`physics-lab`, #136), whose bodies
    /// are the movers.
    running: Option<Box<dyn Running>>,
    /// The impostors' bakes under way (D-075 step 4), before the run's first counted frame
    /// (`Context::preparing`), the kinds baked so far, and the set they are for.
    impostor_baker: Option<forge_render::impostor::ImpostorBaker>,
    impostor_kinds: Vec<forge_render::impostor::ImpostorKind>,
    impostor_set: Option<forge_render::impostor::ImpostorSet>,
    /// The impostors drawn, once baked.
    impostors: Option<forge_render::impostor::Impostors>,
    /// What surrounds the scene (the scene's `Look`).
    backdrop: Backdrop,
    /// The liquid's tank's corner in the scene, and the scene's ticks between its log lines.
    liquid_corner: Vec3,
    liquid_log: u64,
    /// Their waves in the lakes and the sea (#107), with the water and the movers.
    wakes: Option<WaterWakes>,
    /// The spray where the water splashes (#107), with the water: the steps' falls, and with
    /// the movers the dropped barrel and the towed one's bow.
    splashes: Option<WaterSplashes>,
    falls: Vec<SplashSource>,
    /// The air the spray drifts in, m/s.
    wind: Vec3,
    /// The most drops alive at once, and those born, over the run.
    splash_peak: u32,
    splash_born: u64,
    /// The scene's particles (D-064), when its look asks for them; the most alive at once, and
    /// those born, over the run.
    particles: Option<forge_render::Particles>,
    particle_peak: u32,
    particle_born: u64,
    /// The scene's clear glass over its built rooms (D-065's part 4), when it has any.
    glass: Option<forge_render::Glass>,
    /// Its pictures of light with no surface (`Running::holograms`), when it has any.
    holograms: Option<forge_render::Holograms>,
    /// `FORGE_GLASS_SETS` (#338's check): the glass given by sets.
    glass_check: Option<GlassCheck>,
    /// `FORGE_LAMP_TABLE` (#338's check): the frames' lamps by stable ids.
    lamp_check: Option<LampCheck>,
    /// `FORGE_CELL_RECORD` (#338's check): the first house as a streamed cell's record.
    cell_check: Option<CellCheck>,
    /// `--lamp-restir`: the lamps by ReSTIR DI (D-065's comparison), and the lamps the frame
    /// lights with, in its order.
    restir: Option<forge_render::LampRestir>,
    /// The scene's fog volumes in the scene frame and their passes (D-099), when it has some.
    fog: Option<SceneFog>,
    kept_lamps: Vec<forge_render::lamps::GpuLamp>,
    /// `--day`: seconds into the day, the metered scene and the automatic exposure (issue #57).
    day_time: f32,
    /// Where the sun is in its cycle (0 sunrise, 0.5 noon, 1 sunset, 1.5 midnight), once
    /// `--day` or `--time-of-day` set it: the ambience's hour (#318).
    sun_cycle: Option<f32>,
    /// The world's sound, once the app has a device (#318).
    world_sound: Option<world_sound::WorldSound>,
    /// The night (D-046, issue #164) with `--day` and `--time-of-day`: where the Moon and the
    /// stars are, the stars on the GPU, and this frame's sky and lights.
    night: Option<forge_render::night::NightSky>,
    /// An environment map as the sky (D-084, `Look::environment`), with the luminance of a unit
    /// of it per unit of the sun's illuminance.
    environment: Option<(forge_render::environment::EnvironmentMap, f32)>,
    celestial: forge_render::night::Celestial,
    night_settings: forge_render::night::NightSettings,
    night_now: Option<(forge_render::night::SkyAt, forge_render::night::NightLights)>,
    meter: LuminanceMeter,
    auto_exposure: AutoExposure,
    /// The player's brightness (`r.brightness`, #377) in `auto_exposure`'s compensation, stops.
    brightness: f32,
    /// Local exposure (D-067, #275): the grid's passes and their settings (X cycles them).
    local_exposure: LocalExposure,
    local_settings: LocalExposureSettings,
    /// The scene's look meters the exposure ([`Look::metered`]).
    look_metered: bool,
    /// The scene's own tone curve ([`Look::tonemap`]), where no flag, file or `--set` names one.
    look_tonemap: Option<Tonemap>,
    /// Seconds the last update advanced.
    step: f32,
    tonemap: Tonemap,
    scene: MeshletScene,
    camera: FlyCamera,
    flags: CullFlags,
    wireframe: bool,
    /// The renderer's settings (D-069, `vars`), registered once the gallery is ready, and the
    /// settings' change count they were last applied at.
    vars: Option<vars::RenderVars>,
    vars_seen: u64,
    frame: u64,
    stats: Vec<FrameStats>,
    gpu_ms: Vec<f64>,
    title_updates: u32,
    /// Seconds flown (`--fly`).
    fly_time: f32,
    /// `--tour`'s path and the seconds flown along it.
    tour: Option<island_demo::Tour>,
    tour_time: f32,
    /// The window's title, before the statistics it shows.
    title: &'static str,
    /// The streamer's frames since the last title.
    streaming: Vec<StreamingStats>,
    /// Frame times (ms) since the last title, and over the whole run (the exit log).
    frame_ms: Vec<f64>,
    run_frame_ms: Vec<f64>,
    /// The captures the app had saved at the last frame, and the frames a capture slowed, left
    /// out of the frame times.
    captures_seen: u64,
    capture_frames: usize,
    /// `--capture-linear`: the capture declared into a frame, saved at the next once the GPU is
    /// done.
    linear_capture: Option<forge_render::linear_capture::LinearCapture>,
    last_frame: Instant,
    /// When the first frame was rendered, until the streamer first settles (nothing wanted
    /// or being read).
    started: Option<Instant>,
    settled: bool,
}

/// The planet: its direction from the scene, low on the left ahead of the ship, and its angular
/// radius (32°, the Earth's from about 5 600 km up), so its face shows its oceans, land and
/// clouds rather than only the haze along its limb (from low orbit, 70°, it was a grey wall).
const PLANET_DIR: Vec3 = Vec3::new(-0.55, -0.45, -0.7);
const PLANET_ANGLE_DEG: f32 = 32.0;

/// `--shadow-denoiser`: which denoiser smooths the sun's soft shadows (D-049).
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum ShadowDenoiserArg {
    /// NVIDIA's SIGMA (NRD, #172).
    Sigma,
    /// AMD's FidelityFX shadow denoiser (#173).
    Ffx,
}

impl ShadowDenoiserArg {
    fn kind(self) -> forge_render::ShadowDenoiserKind {
        match self {
            Self::Sigma => forge_render::ShadowDenoiserKind::Sigma,
            Self::Ffx => forge_render::ShadowDenoiserKind::Ffx,
        }
    }
}

/// The sky of space (`--lab space`, the owner's ask of 2026-10-03): the asteroids' starfield and
/// the sun's disc, and an Earth-like planet under its atmosphere seen from orbit (D-023's
/// models), drawn where the geometry left the depth clear, in place of the ground's sky. Its shaded
/// sides take space's constant fill (no sky's light, no probes), occluded by GTAO.
struct SpaceSky {
    starfield: Starfield,
    /// The planet's air, and the camera from its centre (km).
    planet: Atmosphere,
    view: Vec3,
}

impl SpaceSky {
    fn new(ctx: &Setup, sun_illuminance: f32) -> Result<Self> {
        let params = AtmosphereParams::earth();
        let view = params.view_from_space(PLANET_DIR, PLANET_ANGLE_DEG.to_radians());
        let mut planet = Atmosphere::new(&ctx.device, &ctx.shaders, params)?;
        planet.planet_view = true;
        let mut starfield = Starfield::faint(&ctx.device, &ctx.shaders, forge_render::HDR_FORMAT)?;
        starfield.sun_illuminance = sun_illuminance;
        Ok(Self {
            starfield,
            planet,
            view,
        })
    }
}

/// The bloom's share at night, of its day's (`Gallery::night_bloom`).
const NIGHT_BLOOM: f32 = 0.25;

/// Metres between the centres of neighbouring props in the gallery.
const SPACING: f32 = 60.0;
/// Props per row of the gallery.
const COLUMNS: u32 = 5;

impl Gallery {
    fn new(
        ctx: &Setup,
        args: Args,
        cooked: Cooked,
        title: &'static str,
        scenario: Option<Box<dyn Scenario>>,
    ) -> Result<Self> {
        let args = island_demo::with_shot(args)?;
        let mut renderer = MeshletRenderer::new(&ctx.device, &ctx.shaders, ctx.extent())?;
        let mut taa = Taa::new(&ctx.device, &ctx.shaders, ctx.extent())?;
        taa.enabled = !args.no_taa;
        taa.bloom_strength = args.bloom;
        let mut bloom = Bloom::new(&ctx.device, &ctx.shaders)?;
        let bloom_on = args.bloom > 0.0;
        let sky_light = !args.no_sky_light;
        let gtao = Gtao::new(&ctx.device, &ctx.shaders)?;
        let meter = LuminanceMeter::new(&ctx.device, &ctx.shaders)?;
        let local_exposure = LocalExposure::new(&ctx.device, &ctx.shaders)?;
        let mut local_settings = LocalExposureSettings {
            enabled: args.local_exposure
                || args.local_exposure_contrast.is_some()
                || args.local_exposure_blend.is_some()
                || args.local_exposure_view,
            view: args.local_exposure_view,
            ..Default::default()
        };
        if let Some((shadows, highlights)) = args.local_exposure_contrast {
            local_settings.shadow_contrast = shadows;
            local_settings.highlight_contrast = highlights;
        }
        if let Some(blend) = args.local_exposure_blend {
            local_settings.blend = blend.clamp(0.0, 1.0);
        }
        // Its compensation once the scene's look is known (`metered_compensation`).
        let mut auto_exposure = AutoExposure::new(args.ev100);
        if let Some(band) = args.meter_band {
            auto_exposure.band = band;
        }
        let ao_on = !args.no_ao;
        // The scene's own look (#216): its sun, white where no air reddens it, and what surrounds
        // it; space's sky (the owner's ask of 2026-10-03) is the stars, the sun's disc and a
        // planet below.
        let look = scenario.as_ref().map(|s| s.look()).unwrap_or_default();
        if let Some([from, to, strength]) = look.bloom_highlights {
            bloom.highlights = Some([from, to]);
            taa.bloom_strength = strength;
        }
        let sky_light_share = look
            .sky_light
            .filter(|k| k.is_finite() && *k > 0.0)
            .unwrap_or(1.0);
        let sky_light_white = look.sky_white.filter(|k| k.is_finite()).unwrap_or(0.0);
        // The sun at `--sun-elevation`, from the default sun's azimuth, through the air: the
        // scene's aerosols (D-101) in it.
        let mut atmosphere_params = AtmosphereParams::earth();
        if let Some(k) = look.aerosols.filter(|k| k.is_finite() && *k > 0.0) {
            atmosphere_params.mie_scattering = atmosphere_params.mie_scattering.map(|m| m * k);
            atmosphere_params.mie_absorption = atmosphere_params.mie_absorption.map(|m| m * k);
        }
        let default_elevation = if args.island.is_some() { 30.0 } else { 63.4 };
        let elevation = args.sun_elevation.unwrap_or(default_elevation).to_radians();
        renderer.sun_dir = Vec3::new(
            0.8 * elevation.cos(),
            elevation.sin(),
            0.6 * elevation.cos(),
        );
        renderer.sun_color = Vec3::from(atmosphere_params.transmittance(
            Vec3::new(0.0, atmosphere_params.bottom_radius + 0.05, 0.0),
            renderer.sun_dir,
            64,
        ));
        // D-088's diffuse bounce, on by default (`r.gi.trace`; the owner, 2026-10-30): where NRD
        // is missing the probes light alone.
        renderer.gi_trace = true;
        // The sun's soft shadows denoised (D-049): by NVIDIA's SIGMA where NRD's library is there
        // (#172), and by AMD's FidelityFX everywhere (#173), the first of them on.
        let mut sun_shadows = Vec::new();
        if !args.no_shadow_denoiser && !args.shadow_reference {
            let dir = nrd_dir();
            match forge_render::SunShadowDenoiser::sigma(&ctx.device, &dir, ctx.extent()) {
                Ok(denoiser) => sun_shadows.push(denoiser),
                Err(error) => tracing::info!(%error, "no NRD: no SIGMA for the sun's shadows"),
            }
            sun_shadows.push(forge_render::SunShadowDenoiser::ffx(
                &ctx.device,
                &ctx.shaders,
                ctx.extent(),
            )?);
        }
        let reflection_history = forge_render::ReflectionHistory::new(&ctx.device, ctx.extent())?;
        let sun_shadow_on = match args.shadow_denoiser {
            _ if sun_shadows.is_empty() => None,
            None => Some(0),
            Some(wanted) => match sun_shadows.iter().position(|d| d.kind() == wanted.kind()) {
                Some(index) => Some(index),
                None => {
                    tracing::warn!(
                        ?wanted,
                        "that denoiser is not there (no NRD?): the other one"
                    );
                    Some(0)
                }
            },
        };
        if let Some(index) = sun_shadow_on {
            let denoiser = &sun_shadows[index];
            tracing::info!(denoiser = denoiser.kind().name(), version = %denoiser.version(), "the sun's shadows denoised (r.shadows.denoiser sets SIGMA, FFX or none)");
        }
        // The shadows' sun: the real one, or softer where a denoiser smooths them (D-049).
        let real = forge_render::starfield::SUN_ANGULAR_RADIUS_1AU;
        let mut sun_scale = match args.sun_size {
            Some(degrees) => degrees.to_radians() / real,
            None if sun_shadow_on.is_some() || args.shadow_reference => {
                forge_render::DENOISED_SUN_RADIUS / real
            }
            None => 1.0,
        };
        // The sun's disc softens the shadows (issue #54).
        if !args.hard_shadows {
            renderer.sun_angular_radius = real * sun_scale;
        }
        let atmosphere = Atmosphere::new(&ctx.device, &ctx.shaders, atmosphere_params)?;
        let sky = GroundSky::new(&ctx.device, &ctx.shaders)?;
        // Local exposure on where the look asks for it (D-067, #275: the owner's look of
        // 2026-10-19, a room seen from a lit hall through its door pitch black without it),
        // with the meter keyed on a lower band and the shadows lifted a little more, which a game
        // measured to read "a bit darker" there and to leave a street view as it was.
        if look.local_exposure && !args.no_local_exposure {
            local_settings.enabled = true;
            if args.local_exposure_contrast.is_none() {
                local_settings.shadow_contrast = LOOK_SHADOW_CONTRAST;
            }
            if args.meter_band.is_none() {
                auto_exposure.band = LOOK_METER_BAND;
            }
        }
        // `--time-of-day` from sunset to sunrise (1 to 2): the night (D-046), not the look's day.
        let by_night = args.time_of_day.is_some_and(|t| t.rem_euclid(2.0) >= 1.0);
        auto_exposure.compensation = metered_compensation(
            args.exposure_compensation,
            look.exposure_compensation,
            by_night,
        );
        match look.exposure_range {
            // `clamp` panics on an inverted or NaN range.
            Some((lo, hi)) if lo.is_finite() && hi.is_finite() && lo <= hi => {
                auto_exposure.range = (lo, hi);
            }
            Some(range) => tracing::warn!(
                ?range,
                "the scene's exposure range is not one: kept the app's"
            ),
            None => {}
        }
        // A scene's own sun level, its lamps set against it.
        if let Some(glow) = look.ray_glow.filter(|g| g.is_finite() && *g >= 0.0) {
            renderer.ray_glow = glow;
        }
        match look.sun_illuminance {
            Some(lux) if lux.is_finite() && lux > 0.0 => renderer.sun_illuminance = lux,
            Some(lux) => tracing::warn!(
                lux,
                "the scene's sun illuminance is not one: kept the app's"
            ),
            None => {}
        }
        let space = (look.backdrop == Backdrop::Space)
            .then(|| SpaceSky::new(ctx, renderer.sun_illuminance))
            .transpose()?;
        if let Some(sun) = look.sun {
            renderer.sun_dir = sun.normalize();
            // Its colour through the air at its own height: it kept the default sun's (63.4°), and
            // a scene's afternoon sun at 34° was lit as at noon.
            renderer.sun_color = Vec3::from(atmosphere_params.transmittance(
                Vec3::new(0.0, atmosphere_params.bottom_radius + 0.05, 0.0),
                renderer.sun_dir,
                64,
            ));
        }
        if look.white_sun {
            renderer.sun_color = Vec3::ONE;
        } else if let Some(hue) = look.sun_color {
            // The authors' hue, at the air's level (its luminance).
            let luma = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
            if hue.is_finite() && hue.min_element() >= 0.0 && luma(hue) > 1e-6 {
                renderer.sun_color = hue * (luma(renderer.sun_color) / luma(hue));
            } else {
                tracing::warn!(?hue, "the scene's sun colour is not one: kept the air's");
            }
        }
        // An environment map as the sky (D-084): loaded once, its sun the scene's at every hour of
        // the day (`--day` and a daytime `--time-of-day` leave it). `--time-of-day` from sunset
        // to sunrise (1 to 2) keeps the night instead (D-046).
        let environment = look
            .environment
            .filter(|_| !by_night)
            .map(|e| -> Result<_> {
                let map = forge_render::environment::EnvironmentMap::load(
                    &ctx.device,
                    std::path::Path::new(e.path),
                )?;
                // Its sun is the scene's, and the sky is scaled against it.
                let scale = match map.sun {
                    Some(sun) => {
                        let illuminance = sun.illuminance().max(1e-9);
                        renderer.sun_dir = Vec3::from(sun.direction).normalize();
                        // Through Forge's atmosphere at the sun's height, its luminance alone:
                        // the photograph keeps its colour and its sky against its sun.
                        let through = if e.through_atmosphere {
                            let t = Vec3::from(atmosphere_params.transmittance(
                                Vec3::new(0.0, atmosphere_params.bottom_radius + 0.05, 0.0),
                                renderer.sun_dir,
                                64,
                            ));
                            t.dot(Vec3::new(0.2126, 0.7152, 0.0722))
                        } else {
                            1.0
                        };
                        tracing::info!(
                            through,
                            lux = renderer.sun_illuminance * through,
                            "the photograph's sun through the atmosphere"
                        );
                        renderer.sun_color = Vec3::from(sun.irradiance) / illuminance * through;
                        // As large as the photograph holds it, unless `--sun-size` or hard
                        // shadows say otherwise; through the scale, which `r.sun_disc` keeps.
                        if args.sun_size.is_none() {
                            sun_scale = sun.angular_radius / real;
                            if renderer.sun_angular_radius > 0.0 {
                                renderer.sun_angular_radius = sun.angular_radius;
                            }
                        }
                        e.scale / illuminance * through
                    }
                    None => e.scale,
                };
                tracing::info!(
                    path = e.path,
                    size = ?map.size,
                    mean_luminance = map.mean_luminance,
                    sun = ?map.sun,
                    scale,
                    "an environment map as the sky"
                );
                Ok((map, scale))
            })
            .transpose()?;
        // Under the ground's sky alone: the night, the clouds.
        let open_sky = look.backdrop == Backdrop::Sky && environment.is_none();
        // The night under the ground's sky (D-046) wherever the day turns: `--day`, `--time-of-day`.
        let night = ((args.day.is_some() || args.time_of_day.is_some()) && open_sky)
            .then(|| {
                let root = forge_app::workspace_root_from(env!("CARGO_MANIFEST_DIR"));
                // The stars against the app's sun, as `set_sun_of_day` lights the night (a scene's
                // own sun level, `Look::sun_illuminance`, binned them 2 EV too dim).
                let mut night = forge_render::night::NightSky::new(
                    &ctx.device,
                    forge_render::starfield::SUN_ILLUMINANCE_1AU,
                    Some(&root),
                )?;
                night.show_real = args.real_sky;
                Ok::<_, forge_gpu::GpuError>(night)
            })
            .transpose()?;
        let mut celestial = forge_render::night::Celestial::default();
        if let Some(age) = args.moon_age {
            celestial.moon_age = age;
        }
        let night_settings = forge_render::night::NightSettings {
            moon_fill: args.moon_fill,
            moonless: args.moonless,
            star_gain: args
                .star_gain
                .unwrap_or(forge_render::night::NightSettings::default().star_gain),
            ..Default::default()
        };
        if night.is_some() {
            // Film's night (D-046): a few stops under what the eye would adapt to.
            auto_exposure.night_stops = args.night_stops;
        }
        // The shade kept darker by day, outdoors, where the look asks (D-093).
        if let Some(adapt) = look.shade_adapt {
            auto_exposure.shade_adapt = adapt;
        }
        // What the light from the heights takes a blocked direction to reflect, where the look
        // says (#418): before the settings are made, which take it for their default.
        if let Some(reflectance) = look.height_reflectance {
            renderer.height_settings.reflectance = reflectance;
            renderer.height_settings.wall_reflectance = reflectance;
            renderer.height_settings.ground_reflectance = reflectance;
        }
        if let Some(reflectance) = look.height_wall_reflectance {
            renderer.height_settings.wall_reflectance = reflectance;
        }
        if let Some(reflectance) = look.height_ground_reflectance {
            renderer.height_settings.ground_reflectance = reflectance;
        }
        // The bounce in the look's colour, and then no colour from the street cubes (#480).
        if let Some(blue) = look.height_bounce_blue {
            renderer.height_settings.bounce_blue = blue;
            renderer.height_settings.cube_tint = false;
        }
        if let Some((darken, brighten)) = look.exposure_speeds {
            auto_exposure.speed_darken = darken;
            auto_exposure.speed_brighten = brighten;
        }
        // The scene's liquid in its glass tank (#156).
        let liquid_setup = scenario.as_ref().and_then(|s| s.liquid());
        let liquid_mode = liquid_setup.as_ref().map(|l| l.mode).unwrap_or_default();
        let liquid = liquid_setup
            .as_ref()
            .map(|l| forge_render::Liquid::new(&ctx.device, &ctx.shaders, l.tank, l.solver, l.look))
            .transpose()?;
        // The scene behind the tank's water, anti-aliased by an FSR of its own before the water
        // bends it (#156, D-070): bent differently every frame, an aliased scene's edges cannot
        // be averaged after.
        let behind_aa = (liquid.is_some() && !args.no_behind_aa)
            .then(|| -> Result<forge_render::FsrUpscaler> {
                let mut behind = forge_render::FsrUpscaler::new(
                    &ctx.device,
                    &ctx.shaders,
                    forge_render::FsrMode::NativeAa,
                    ctx.extent(),
                )?;
                behind.group = forge_render::FsrGroup::Liquid;
                Ok(behind)
            })
            .transpose()?;
        // The cloud layer (#145), over the given share of the sky; none at 0, nor in space, nor on the
        // tank's bench, nor in the sharpness room.
        let clouds = (args.clouds > 0.0 && open_sky)
            .then(|| Clouds::new(&ctx.device, &ctx.shaders, ctx.extent()))
            .transpose()?;
        // DLAA (D-045) where the device has DLSS.
        let dlaa = if wants_dlaa(&args) {
            let dlss = forge_render::DlssUpscaler::new(
                &ctx.device,
                forge_render::DlssMode::Dlaa,
                ctx.extent(),
            )?;
            if dlss.is_none() && args.dlaa {
                tracing::warn!(
                    "DLAA is not available (it needs --features dlss, the Streamline SDK in streamline-sdk/ and an RTX GPU): FSR instead"
                );
            }
            dlss
        } else {
            None
        };
        // FSR 3.1 (D-070) wherever DLAA does not run, unless the anti-aliasing is off.
        let fsr = (!args.no_taa && args.settings.asked_aa() != Some("off") && dlaa.is_none())
            .then(|| {
                forge_render::FsrUpscaler::new(
                    &ctx.device,
                    &ctx.shaders,
                    forge_render::FsrMode::NativeAa,
                    ctx.extent(),
                )
            })
            .transpose()?;
        // AMD's FSR through its DLLs (#361), beside the FSR made at the start.
        let ffx_tried = fsr.is_some();
        let ffx = fsr
            .as_ref()
            .and_then(|_| amd_fsr(args.fsr_amd, &ctx.device, ctx.extent()));
        let mut display = forge_render::Display::new(&ctx.device, &ctx.shaders, ctx.output.format)?;
        // The scene's own grading table (D-100), shown under `r.tonemap lut`.
        display.set_grading(look.grading)?;
        // Known before the scene, whose streamed pages it loads first (#121).
        let mut camera = start_camera(&args, scenario.as_ref().map(|s| s.camera()))?;
        if let Some(fov) = args.fov {
            camera.fov_y = fov.clamp(0.5, 120.0).to_radians();
        }
        let tour = if args.tour {
            Some(island_demo::Tour::new(&args)?)
        } else {
            None
        };
        if let Some(tour) = &tour {
            tour.place(&mut camera, 0.0);
            tracing::info!(seconds = %format_args!("{:.0}", tour.seconds()), "the island's tour");
        }
        if args.island.is_some() {
            let shots: Vec<String> = island_demo::island_shots()
                .iter()
                .map(|s| {
                    let v = s.view();
                    format!(
                        "{} at {:.2}: {:.0},{:.1},{:.0},{:.1},{:.0}",
                        s.name, s.time, v[0], v[1], v[2], v[3], v[4]
                    )
                })
                .collect();
            tracing::info!(shots = %shots.join("  "), "the island's golden shots (--shot)");
        }
        let mut running = None;
        let mut sand = None;
        let (scene, placed) = if let Some(scenario) = scenario {
            let (scene, built) = scenario.build(ctx, &args, cooked)?;
            if scene.streams_textures() {
                renderer.enable_texture_feedback(&ctx.device, &ctx.shaders)?;
            }
            log_rays(&scene);
            running = Some(built);
            (scene, Vec::new())
        } else if args.gallery {
            build_gallery(ctx, &args, cooked)?
        } else if args.island.is_some() {
            let (scene, window) = build_island(ctx, &args, cooked, &camera)?;
            sand = Some(window);
            (scene, Vec::new())
        } else {
            (build_city(ctx, &args, cooked, &camera)?, Vec::new())
        };
        let mut flags = CullFlags(CullFlags::CONE | CullFlags::FRUSTUM);
        // A scene authored as one room: SHaRC everywhere under `r.gi.cache auto` (D-090), the
        // default but in a scripted run.
        if look.indoors {
            flags.0 |= CullFlags::INDOORS;
        }
        let cache_default = crate::vars::gi_cache_default(&args.settings);
        if cache_default == forge_render::settings::GI_CACHE_AUTO {
            flags.0 |= CullFlags::SHARC_AUTO;
        }
        // The city's views list 0.44–1.03 M clusters on their first frame, the island's 0.45 M:
        // reserved up front (16 MiB a frame slot, what growing reached anyway), no frame drops
        // any. Grown on demand, the first two frames missed the nearest buildings and rocks
        // (their fine clusters), a pop at the start whose trace TAA carried to frame 60.
        renderer.reserve_visible(1 << 21);
        if !args.no_lod {
            flags.0 |= CullFlags::LOD;
        } else {
            renderer.reserve_visible(scene.finest_clusters);
        }
        if !args.no_occlusion {
            flags.0 |= CullFlags::OCCLUSION;
        }
        if !args.no_shadows {
            flags.0 |= CullFlags::SHADOWS;
        }
        if args.show_ao {
            flags.0 |= CullFlags::SHOW_AO;
        }
        if args.show_gi {
            flags.0 |= CullFlags::SHOW_GI;
        }
        if args.show_regions {
            flags.0 |= CullFlags::SHOW_REGIONS;
        }
        if args.show_ladder {
            flags.0 |= CullFlags::SHOW_LADDER;
        }
        if !args.no_reflections {
            flags.0 |= CullFlags::SKY_REFLECTIONS;
        }
        if !args.no_ray_reflections {
            flags.0 |= CullFlags::RAY_REFLECTIONS;
        }
        if args.show_culled {
            flags.0 |= CullFlags::SHOW_CULLED;
        }
        if args.shadow_reference {
            flags.0 |= CullFlags::SHADOW_REFERENCE;
        }
        // The probes trace the scene's TLAS (issue #53).
        let probes_on = !args.no_probes;
        let probe_rays = args
            .probe_rays
            .unwrap_or(look.probes.map_or(ProbeParams::default().rays, |p| p.0));
        anyhow::ensure!(
            (64..=256).contains(&probe_rays),
            "--probe-rays takes 64 to 256"
        );
        let probe_cascades = args
            .probe_cascades
            .unwrap_or(look.probes.map_or(ProbeParams::default().cascades, |p| p.2));
        anyhow::ensure!(
            (1..=forge_render::probes::MAX_CASCADES as u32).contains(&probe_cascades),
            "--probe-cascades takes 1 to {}",
            forge_render::probes::MAX_CASCADES
        );
        anyhow::ensure!(
            (1..=8).contains(&args.probe_cadence),
            "--probe-cadence takes 1 to 8"
        );
        let mut region_check = None;
        let mut cell_rooms = None;
        // The rooms, for the exposure's test of the camera standing indoors.
        let mut exposure_rooms = Vec::new();
        // The cubes the screen's reflections read on a miss (D-108): by hand, and the scene's rooms.
        let cube_volumes = {
            use forge_render::reflection_cubes::CubeVolume;
            let origin = scene.origin();
            let to_scene = |p: glam::DVec3| forge_render::CellPos::from_f64(p).relative_to(origin);
            let mut volumes: Vec<CubeVolume> = args
                .reflection_cube
                .iter()
                .filter_map(|text| {
                    let v: Vec<f64> = text.split(',').filter_map(|n| n.parse().ok()).collect();
                    let [x, y, z, hx, hy, hz] = v[..] else {
                        tracing::warn!(text, "a reflection cube is x,y,z,hx,hy,hz");
                        return None;
                    };
                    let center = glam::DVec3::new(x, y, z);
                    let half = glam::DVec3::new(hx, hy, hz);
                    Some(CubeVolume::aligned(
                        to_scene(center),
                        to_scene(center - half),
                        to_scene(center + half),
                    ))
                })
                .collect();
            let rooms = running.as_ref().filter(|_| !args.no_regions);
            volumes.extend(rooms.into_iter().flat_map(|running| {
                use forge_render::RegionKind;
                let regions = running.probe_regions();
                // The panes a curtain is drawn across for the night (D-080 step 2), their corners
                // in the scene frame: the opening one lies in is shut, and its room's cube lights
                // nothing on the street's side of it (#469).
                let curtained: Vec<glam::Vec3> = {
                    let panes = running.glass();
                    panes
                        .positions
                        .iter()
                        .zip(&panes.curtain)
                        .filter(|(_, curtain)| **curtain > 0.0)
                        .map(|(p, _)| to_scene(p.as_dvec3()))
                        .collect()
                };
                // A region's prism in the scene frame: its outline on the ground, its floor and
                // its ceiling.
                let prism = |v: &forge_render::RegionVolume| {
                    let at = |c: glam::Vec2, y: f32| {
                        to_scene(glam::DVec3::new(
                            f64::from(c.x),
                            f64::from(y),
                            f64::from(c.y),
                        ))
                    };
                    let corners = v.corners.map(|c| {
                        let p = at(c, v.floor);
                        glam::Vec2::new(p.x, p.z)
                    });
                    (
                        corners,
                        at(v.corners[0], v.floor).y,
                        at(v.corners[0], v.ceiling).y,
                    )
                };
                // The houses' bodies (their footprints, from the ground to their top ceilings):
                // a side of a room's box past which there is none is an outer wall of its house,
                // whose outer face takes the street's lamps (#472).
                let bodies: Vec<([glam::Vec2; 4], f32, f32)> = regions
                    .iter()
                    .filter(|v| v.kind == RegionKind::Solid)
                    .map(&prism)
                    .collect();
                let in_a_body = |p: glam::Vec3| {
                    let at = glam::Vec2::new(p.x, p.z);
                    bodies.iter().any(|(corners, floor, ceiling)| {
                        // In a convex outline: on one side of every edge (a triangle's comes
                        // with a corner twice, an edge of no length).
                        let (mut left, mut right) = (false, false);
                        for k in 0..4 {
                            let (a, b) = (corners[k], corners[(k + 1) % 4]);
                            let side = (b - a).perp_dot(at - a);
                            left |= side > 1e-6;
                            right |= side < -1e-6;
                        }
                        p.y >= *floor && p.y <= *ceiling && !(left && right)
                    })
                };
                // The rooms' own boxes, turned with them (#415).
                let rooms: Vec<(u32, CubeVolume)> = regions
                    .iter()
                    .filter(|v| v.kind == RegionKind::Room)
                    .map(|v| {
                        let (corners, floor, ceiling) = prism(v);
                        let room = CubeVolume::of_room(corners, floor, ceiling);
                        (v.region, room.with_outer_walls(in_a_body))
                    })
                    .collect();
                // The openings each room is lit through (#417): its windows' recesses and its
                // doorways, each given to the volume of its room nearest it (an open room may be
                // several volumes).
                let mut openings = vec![Vec::new(); rooms.len()];
                for v in &regions {
                    let sides = match v.kind {
                        RegionKind::Recess => [v.region, 0],
                        RegionKind::Doorway if v.other != v.region => [v.region, v.other],
                        RegionKind::Doorway => [v.region, 0],
                        _ => continue,
                    };
                    let (corners, floor, ceiling) = prism(v);
                    let middle = (corners[0] + corners[1] + corners[2] + corners[3]) * 0.25;
                    let middle = Vec3::new(middle.x, 0.0, middle.y);
                    for side in sides.into_iter().filter(|side| *side != 0) {
                        let nearest = rooms
                            .iter()
                            .enumerate()
                            .filter(|(_, (region, _))| *region == side)
                            .min_by(|a, b| {
                                let (a, b) =
                                    (a.1.1.ground_distance(middle), b.1.1.ground_distance(middle));
                                a.total_cmp(&b)
                            });
                        if let Some((k, (_, room))) = nearest
                            && let Some(portal) = room.portal_of(corners, floor, ceiling)
                        {
                            // A window, or a door whose other side is no room: the sun may come
                            // in through it.
                            openings[k].push(forge_render::reflection_cubes::CubePortal {
                                outside: v.kind == RegionKind::Recess || sides.contains(&0),
                                shut: curtained.iter().any(|p| portal.holds(*p)),
                                ..portal
                            });
                        }
                    }
                }
                tracing::info!(
                    rooms = rooms.len(),
                    with_outer_walls = rooms
                        .iter()
                        .filter(|(_, room)| room.outer.contains(&true))
                        .count(),
                    openings = openings.iter().map(Vec::len).sum::<usize>(),
                    most = openings.iter().map(Vec::len).max().unwrap_or(0),
                    more_than_said = openings
                        .iter()
                        .filter(|o| o.len() > forge_render::reflection_cubes::CUBE_OUTLINES)
                        .count(),
                    "the rooms' cubes and the openings they are lit through"
                );
                rooms
                    .into_iter()
                    .zip(openings)
                    .map(|((region, room), openings)| room.lit_through(openings).in_region(region))
                    .collect::<Vec<_>>()
            }));
            volumes
        };
        // The scene's rooms (D-068), from the world frame to the scene's: the probes' regions, and
        // with rays or without them the exposure's test of the camera standing indoors. Taken
        // with the probes alone, the tier without rays kept the day's exposure inside a house,
        // 2.4 stops under the traced tier's on a landing.
        let volumes: Vec<forge_render::RegionVolume> = running
            .as_ref()
            .filter(|_| !args.no_regions)
            .map_or_else(Vec::new, |running| {
                let origin = scene.origin();
                let to_scene = |x: f32, y: f32, z: f32| {
                    forge_render::CellPos::from_f64(glam::DVec3::new(
                        f64::from(x),
                        f64::from(y),
                        f64::from(z),
                    ))
                    .relative_to(origin)
                };
                running
                    .probe_regions()
                    .into_iter()
                    .map(|v| forge_render::RegionVolume {
                        corners: v.corners.map(|c| {
                            let p = to_scene(c.x, 0.0, c.y);
                            glam::Vec2::new(p.x, p.z)
                        }),
                        floor: to_scene(0.0, v.floor, 0.0).y,
                        ceiling: to_scene(0.0, v.ceiling, 0.0).y,
                        ..v
                    })
                    .collect()
            });
        exposure_rooms.clone_from(&volumes);
        let mut probes = if ctx.device.features().ray_query && scene.rays().is_some() {
            let scene_regions = running.as_ref().filter(|_| !args.no_regions);
            // Rooms lit by probe grids of their own (D-078) wherever the scene gives rooms, or says it
            // will (its look's `probe_room_grids`: a scene that streams its rooms in, #338, gives none
            // at the start).
            let room_grids = !args.no_probe_rooms
                && (look.probe_room_grids.is_some()
                    || volumes
                        .iter()
                        .any(|v| v.kind == forge_render::RegionKind::Room));
            let params = ProbeParams {
                rays: probe_rays,
                cascades: probe_cascades,
                cadence: args.probe_cadence,
                spacing: args
                    .probe_spacing
                    .unwrap_or(look.probes.map_or(ProbeParams::default().spacing, |p| p.1)),
                movers: look.probes_see_movers,
                // Of the open sky's light as it is: the lookup's holds the scene's share.
                far_room_sky: args
                    .probe_far_sky
                    .or(look.probe_far_room_sky)
                    .unwrap_or(ProbeParams::default().far_room_sky)
                    / sky_light_share,
                far_room_daylight: args
                    .probe_far_daylight
                    .or(look.probe_far_room_daylight)
                    .filter(|&k| k > 0.0),
                far_room_lamps: args
                    .probe_far_lamps
                    .as_ref()
                    .map(|v| {
                        [
                            v.first().copied().unwrap_or(0.0),
                            v.get(1).copied().unwrap_or(0.0),
                        ]
                    })
                    .or(look.probe_far_room_lamps)
                    .filter(|&[b, u]| b > 0.0 || u > 0.0),
                sample_bias: args
                    .probe_bias
                    .as_ref()
                    .map_or(ProbeParams::default().sample_bias, |b| {
                        [b[0], b.get(1).copied().unwrap_or(0.0)]
                    }),
                counts: args
                    .probe_counts
                    .as_ref()
                    .filter(|c| c.len() == 3)
                    .map_or(ProbeParams::default().counts, |c| [c[0], c[1], c[2]]),
                finest_counts: args
                    .probe_finest
                    .as_ref()
                    .filter(|c| c.len() == 3)
                    .map(|c| [c[0], c[1], c[2]]),
                rooms: room_grids.then(|| {
                    let scene = look.probe_room_grids.unwrap_or_default();
                    forge_render::RoomGridParams {
                        radius: args.probe_rooms.unwrap_or(scene.radius),
                        spacing: args
                            .probe_room_spacing
                            .as_ref()
                            .map_or(scene.spacing, |s| s[0]),
                        height_spacing: args
                            .probe_room_spacing
                            .as_ref()
                            .and_then(|s| s.get(1).copied())
                            .unwrap_or(scene.height_spacing),
                        rays: args.probe_room_rays.or(scene.rays),
                        probes: args.probe_room_pool.unwrap_or(scene.probes),
                        region_probes: args.probe_room_region.unwrap_or(scene.region_probes),
                    }
                }),
                ..ProbeParams::default()
            };
            let mut probes = Probes::new(&ctx.device, &ctx.shaders, params)?;
            if scene_regions.is_some() {
                if !volumes.is_empty() {
                    tracing::info!(volumes = volumes.len(), "probe regions");
                }
                // A check of #338's region sets: `FORGE_REGION_SETS` gives the probes the rooms
                // as sets, the volumes whose footprints touch together (a house, a row), and
                // `=toggle` removes the first set at frame 100 and adds it again at frame 150.
                // `FORGE_CELL_RECORD` (#338's check of a cell's record) gives the same sets but
                // the first, whose rooms are the house its record adds (`CellCheck`).
                let record = std::env::var("FORGE_CELL_RECORD").is_ok();
                let sets = std::env::var("FORGE_REGION_SETS")
                    .ok()
                    .or_else(|| record.then(String::new));
                match sets {
                    Some(mode) if !volumes.is_empty() => {
                        let groups = touching_groups(&volumes);
                        probes.reserve_regions(
                            &ctx.device,
                            forge_render::RegionCapacity::new(
                                2 * volumes.len() as u32,
                                groups.len() as u32 + 8,
                            ),
                        )?;
                        let mut first = None;
                        for group in groups.iter().skip(usize::from(record)) {
                            let id = probes.add_regions(&ctx.device, group)?;
                            first.get_or_insert(id);
                        }
                        tracing::info!(sets = groups.len(), "probe region sets (#338's check)");
                        if record {
                            cell_rooms = Some(groups[0].clone());
                        } else {
                            region_check = (mode == "toggle")
                                .then(|| first.map(|id| (id, groups[0].clone())))
                                .flatten();
                        }
                    }
                    _ => probes.set_regions(&ctx.device, &volumes)?,
                }
            }
            let p = probes.params();
            tracing::info!(
                probes = p.probe_count(),
                cascades = p.cascades,
                spacing_m = p.spacing,
                rays = p.rays,
                cadence = p.cadence,
                mib = %format_args!("{:.1}", probes.bytes() as f64 / f64::from(1 << 20)),
                "diffuse light probes"
            );
            Some(probes)
        } else {
            None
        };
        // The island's sea (issue #105): three cascades of FFT waves on the async compute
        // queue, their spectra from the CPU's. With it, the steps' falls that splash (#107) and
        // the air the spray drifts in: the sea's wind, slowed near the water.
        let mut falls = Vec::new();
        let mut wind = Vec3::ZERO;
        let water = if let Some(running) = running.as_mut() {
            // The scene's own water: the lab's sea (#138), the flood's pool (#144).
            running.water(ctx, &args)?
        } else if args.island.is_some() && args.water() {
            let seed = forge_core::Seed::new(world().island.seed.value()).derive(0x5EA);
            let oceans: Vec<Ocean> = OceanParams::cascades(seed).map(Ocean::new).into();
            let sea = &oceans[0].params;
            let (sin, cos) = (sea.wind_direction as f32).sin_cos();
            wind = SPRAY_WIND * sea.wind_speed as f32 * Vec3::new(cos, 0.0, sin);
            let descs: Vec<WaterCascadeDesc> = oceans
                .iter()
                .map(|o| {
                    let omega = o.mean_frequency();
                    WaterCascadeDesc {
                        patch: o.params.patch as f32,
                        choppiness: o.params.choppiness as f32,
                        samples: o.gpu_samples(),
                        omega: omega as f32,
                        shelf: forge_procgen::tma(omega, o.params.depth) as f32,
                    }
                })
                .collect();
            let water = WaterCascades::new(&ctx.device, &ctx.shaders, &descs)?;
            tracing::info!(
                cascades = water.len(),
                patches_m = ?oceans.iter().map(|o| o.params.patch).collect::<Vec<_>>(),
                significant_height_m = %format_args!(
                    "{:.2}",
                    oceans.iter().map(|o| o.significant_wave_height().powi(2)).sum::<f64>().sqrt()
                ),
                periods_s = %descs
                    .iter()
                    .map(|d| format!("{:.2}", std::f32::consts::TAU / d.omega))
                    .collect::<Vec<_>>()
                    .join(", "),
                mib = %format_args!("{:.1}", water.bytes() as f64 / f64::from(1 << 20)),
                "sea cascades"
            );
            // The shore the waves feel: the island's floor and its coast distance, and the
            // trains that come in to it, timed over the floor's profile.
            let height = island_heights();
            let coast = forge_procgen::coast_distance(&height, 0.0, &TaskPool::client());
            let half = (0.5 * height.extent()) as f32;
            let profile = ShoreProfile::new(&height, &coast, 0.0, SHORE_BIN, SHORE_BINS);
            let tables: Vec<_> = SHORE_TRAINS.iter().map(|t| t.table(&profile)).collect();
            let trains: Vec<WaterShoreTrain> = SHORE_TRAINS
                .iter()
                .zip(&tables)
                .map(|(t, table)| WaterShoreTrain {
                    omega: t.omega() as f32,
                    height: t.height as f32,
                    table,
                })
                .collect();
            tracing::info!(
                depth_m = %[50.0, 100.0, 200.0, 500.0]
                    .map(|d| format!("{d:.0} m out {:.1}", profile.depth_at(d)))
                    .join(", "),
                seconds_to_shore_from_200_m = %tables
                    .iter()
                    .map(|t| format!("{:.0}", t[(200.0 / SHORE_BIN) as usize][0]))
                    .collect::<Vec<_>>()
                    .join(", "),
                "shore trains"
            );
            let IslandRivers {
                rivers,
                mouths,
                stones,
                lakes,
                falls: island_falls,
            } = island_ribbons(&height);
            falls = island_falls;
            let surface = WaterSurface::new(
                &ctx.device,
                &ctx.shaders,
                Some(WaterShore {
                    texels: height.size,
                    spacing: height.spacing as f32,
                    origin: [-half, -half],
                    floor: &height.data,
                    coast: &coast.data,
                    bin: SHORE_BIN as f32,
                    trains: &trains,
                    rivers: &rivers,
                    mouths: &mouths,
                    stones: &stones,
                    lakes: &lakes,
                    dry_land: false,
                }),
            )?;
            tracing::info!(
                mib = %format_args!("{:.1}", surface.river_bytes() as f64 / f64::from(1 << 20)),
                "the rivers' points and the ground they rest on"
            );
            Some((water, surface, oceans))
        } else {
            None
        };
        if let Some(name) = &args.focus {
            let prop = placed
                .iter()
                .find(|p| &p.name == name)
                .ok_or_else(|| anyhow::anyhow!("no prop named {name:?}"))?;
            // Seen from the south-east, a little above, the bounds filling most of the view.
            let (yaw, distance) = (0.6_f32, prop.radius * 2.2);
            let offset = Vec3::new(yaw.sin(), 0.35, yaw.cos()) * distance;
            camera.position = prop.center + offset;
            camera.yaw = yaw;
            camera.pitch = -(0.35_f32).atan();
            camera.speed = prop.radius.max(2.0);
        }
        // The movers (#79): barrels afloat on the island's largest rivers (#177).
        let barrels = (args.movers > 0 && args.island.is_some())
            .then(|| -> Result<Barrels> {
                let start = Instant::now();
                let heights = island_heights();
                let IslandRivers { rivers, lakes, .. } = island_ribbons(&heights);
                let barrels = Barrels::new(&heights, rivers, lakes, args.movers)?;
                // Views with the fixed step: of the first barrel at frame 60 (a second in) from 4 m
                // to its side and 1.5 m over it; of the first moored barrel the water runs past at
                // 1.2 m/s or more, from 6 m to its side and 7 m over it, looking a little
                // downstream; and of the towed barrel at frame 300, its wake grown, from 10 m
                // inside its circle and 8 m over it, looking back along its wake (#107).
                let view = barrels.view_of(0, 1.0, 4.0, 1.5, 0.0);
                // And of the first log and the first crate (#177), the same way.
                let log = if args.movers > 4 {
                    barrels.view_of(3, 1.0, 5.0, 2.0, 0.0)
                } else {
                    String::from("none")
                };
                let crate_ = if args.movers > 7 {
                    barrels.view_of(6, 1.0, 4.0, 1.5, 0.0)
                } else {
                    String::from("none")
                };
                let moored = barrels.moored_in(1.2).map_or(String::from("none"), |k| {
                    barrels.view_of(k, 0.0, 6.0, 7.0, 1.5)
                });
                let towed = if barrels.towing() {
                    barrels.view_of(args.movers - 1, 5.0, 10.0, 8.0, -4.0)
                } else {
                    String::from("none")
                };
                // The dropped barrel (#107's splashes) from 6 m off and 1.5 m over the water,
                // looking at where it meets it; with the fixed step it first does 2.73 s in, at
                // frame 164.
                let dropped = barrels
                    .drop_at()
                    .map_or(String::from("none"), |(at, level)| {
                        let eye = Vec3::new(at.x, level + 1.5, at.y + 6.0);
                        let look = (Vec3::new(at.x, level + 0.6, at.y) - eye).normalize();
                        format!(
                            "{:.1},{:.2},{:.1},0.0,{:.1}",
                            eye.x,
                            eye.y,
                            eye.z,
                            look.y.asin().to_degrees()
                        )
                    });
                tracing::info!(
                    movers = args.movers,
                    rivers = barrels.rivers(),
                    tiles = barrels.tiles,
                    ms = start.elapsed().as_millis(),
                    %view,
                    %log,
                    crate_view = %crate_,
                    %moored,
                    %towed,
                    %dropped,
                    tow_radius_m = barrels.tow_radius(),
                    "barrels afloat on the rivers (--movers)"
                );
                Ok(barrels)
            })
            .transpose()?;
        let wakes = (barrels.is_some() && water.is_some() && !args.no_wakes)
            .then(|| WaterWakes::new(&ctx.device, &ctx.shaders))
            .transpose()?;
        // `--walker X,Z` (#196): the island's walker on the ground there from the first frame.
        let walker = match &args.walker {
            Some(at) if running.is_none() && args.island.is_some() => {
                let at = match at.as_slice() {
                    [] => Vec3::new(0.0, 0.0, island_beach() as f32),
                    [x, rest @ ..] => Vec3::new(*x, 0.0, rest.first().copied().unwrap_or(0.0)),
                };
                let layers = sand.as_ref().map(island_sand::SandWindow::layers);
                Some(island_walk::Walker::new(island_drawn(), at, layers)?)
            }
            _ => None,
        };
        // With the water, or the yard's spray (#192).
        let splashes = ((water.is_some() || look.splashes) && !args.no_splashes)
            .then(|| WaterSplashes::new(&ctx.device, &ctx.shaders))
            .transpose()?;
        if splashes.is_some() {
            tracing::info!(
                falls = falls.len(),
                wind = %format_args!("{:.1},{:.1},{:.1}", wind.x, wind.y, wind.z),
                capacity = forge_render::SPLASH_CAPACITY,
                "splashes"
            );
        }
        // The scene's particles (D-064), with its look.
        let mut particles = (look.particles && !args.no_particles)
            .then(|| {
                forge_render::Particles::new(
                    &ctx.device,
                    &ctx.shaders,
                    forge_render::particles::effects(),
                )
            })
            .transpose()?;
        if let Some(particles) = particles.as_mut().filter(|_| look.particle_lamps) {
            particles.light_by_lamps(&ctx.device, &ctx.shaders)?;
        }
        // A check of #338's lamp table: `FORGE_LAMP_TABLE` gives the frames their lamps by stable
        // ids, in sets in a table with dark places, the far lamps made again at run time;
        // `=toggle=K` removes set K at frame 100 and adds it again at frame 150.
        let lamp_check = match (std::env::var("FORGE_LAMP_TABLE").ok(), running.as_mut()) {
            (Some(mode), Some(running)) if !args.no_lamps => {
                let check = LampCheck::new(&running.lamps(0.0), &mode);
                tracing::info!(sets = check.sets.len(), "lamp table (#338's check)");
                Some(check)
            }
            _ => None,
        };
        // A check of #338's cell record: `FORGE_CELL_RECORD` gives the first house's rooms
        // (`cell_rooms`), the lamps lighting them and the panes over them as one streamed cell's
        // sets, the rest by sets beside them; `=toggle` takes the house out at frame 100 and
        // in again at 150.
        let mut cell_check = match (cell_rooms, running.as_mut()) {
            (Some(rooms), Some(running)) if !args.no_lamps => {
                let origin = scene.origin();
                let lamps: Vec<_> = running
                    .lamps(0.0)
                    .into_iter()
                    .map(|l| forge_render::lamps::Lamp {
                        position: forge_render::CellPos::from_f64(l.position.as_dvec3())
                            .relative_to(origin),
                        ..l
                    })
                    .collect();
                let toggle = std::env::var("FORGE_CELL_RECORD").is_ok_and(|m| m == "toggle");
                Some(CellCheck::new(&lamps, rooms, toggle))
            }
            _ => None,
        };
        // The scene's clear glass (D-065's part 4), from the world frame to the scene's.
        let mut glass = None;
        let mut glass_check = None;
        if let Some(running) = running.as_ref().filter(|_| !args.no_glass) {
            let mut panes = running.glass();
            // Its rooms' lamps by their ids in the table under #338's check.
            if let Some(check) = &lamp_check {
                for l in &mut panes.lamp {
                    if let Some(&id) = check.ids.get(*l as usize) {
                        *l = id;
                    }
                }
            }
            if !panes.is_empty() {
                let origin = scene.origin();
                for p in &mut panes.positions {
                    *p = forge_render::CellPos::from_f64(p.as_dvec3()).relative_to(origin);
                }
                // A check of #338's pane sets: `FORGE_GLASS_SETS` gives the glass its panes by
                // sets of 256 ids, and `=toggle` removes the first set at frame 100 and adds it
                // again at frame 150 (`=toggle=K`: set K).
                let made = match std::env::var("FORGE_GLASS_SETS").ok() {
                    // `FORGE_CELL_RECORD`: the house's panes to its record, their lamps the
                    // house's own; the rest one set, their lamps by their ids in the table.
                    _ if cell_check.is_some() => {
                        let check = cell_check.as_mut().expect("the cell check");
                        let (mut house, mut rest) = split_panes(&panes, |t| check.holds(&panes, t));
                        for l in &mut rest.lamp {
                            *l = check
                                .ids
                                .get(*l as usize)
                                .copied()
                                .flatten()
                                .unwrap_or(forge_render::NO_LAMP);
                        }
                        for l in &mut house.lamp {
                            *l = check
                                .house
                                .iter()
                                .position(|&h| h as u32 == *l)
                                .map_or(forge_render::NO_LAMP, |k| k as u32);
                        }
                        let key = house.pane.iter().copied().min().unwrap_or(0);
                        for p in &mut house.pane {
                            *p -= key;
                        }
                        let ids = panes.pane.iter().max().map_or(1, |&p| p + 1);
                        let mut made = forge_render::Glass::with_capacity(
                            &ctx.device,
                            &ctx.shaders,
                            forge_render::GlassCapacity {
                                corners: 2 * panes.positions.len() as u32,
                                panes: 3 * ids,
                                lamps: check.table.lamps().len() as u32,
                            },
                        )?;
                        if !rest.is_empty() {
                            made.add_panes(&ctx.device, &rest, 0)?;
                        }
                        let corners = check.sets.regions.iter().flat_map(|v| v.corners);
                        let n = 4 * check.sets.regions.len().max(1);
                        let middle = corners.fold(glam::Vec2::ZERO, |a, c| a + c) / n as f32;
                        tracing::info!(
                            triangles = house.triangle_count(),
                            lamps = check.house.len(),
                            rooms = check.sets.regions.len(),
                            at = ?(scene.origin().offset(glam::Vec3::new(middle.x, 0.0, middle.y))).to_f64(),
                            "a house's panes to its record (#338's check)"
                        );
                        check.sets.panes = house;
                        check.sets.key = key;
                        made
                    }
                    Some(mode) => {
                        let sets = glass_check_sets(&panes);
                        let lamps = panes
                            .lamp
                            .iter()
                            .filter(|&&l| l != forge_render::NO_LAMP)
                            .max()
                            .map_or(0, |&l| l + 1);
                        let ids = panes.pane.iter().max().map_or(1, |&p| p + 1);
                        let mut made = forge_render::Glass::with_capacity(
                            &ctx.device,
                            &ctx.shaders,
                            forge_render::GlassCapacity {
                                corners: 2 * panes.positions.len() as u32,
                                panes: 2 * ids + GLASS_CHECK_PANES,
                                lamps,
                            },
                        )?;
                        let mut check = GlassCheck {
                            sets: Vec::new(),
                            toggle: mode
                                .strip_prefix("toggle")
                                .map(|k| k.trim_start_matches('=').parse().unwrap_or(0)),
                        };
                        for (set, key) in sets {
                            let id = made.add_panes(&ctx.device, &set, key)?;
                            check.sets.push((id, set, key));
                        }
                        tracing::info!(sets = check.sets.len(), "glass pane sets (#338's check)");
                        glass_check = Some(check);
                        made
                    }
                    None => forge_render::Glass::new(&ctx.device, &ctx.shaders, &panes)?,
                };
                tracing::info!(
                    triangles = made.triangle_count(),
                    kib = made.bytes() / 1024,
                    "clear glass"
                );
                glass = Some(made);
            }
        }
        // Its pictures of light with no surface, from the world frame to the scene's.
        let holograms = match running
            .as_ref()
            .map(|r| r.holograms())
            .filter(|h| !h.is_empty())
        {
            Some(mut panes) => {
                let origin = scene.origin();
                for p in &mut panes.positions {
                    *p = forge_render::CellPos::from_f64(p.as_dvec3()).relative_to(origin);
                }
                let made = forge_render::Holograms::new(&ctx.device, &ctx.shaders, &panes)?;
                tracing::info!(
                    triangles = made.triangle_count(),
                    kib = made.bytes() / 1024,
                    "holograms"
                );
                Some(made)
            }
            None => None,
        };
        // The scene's grass near the camera (#300, `--grass`), from the world frame to the
        // scene's.
        if let (Some(reach), Some((mut map, row))) =
            (args.grass, running.as_ref().and_then(|r| r.grass()))
        {
            let shift =
                forge_render::CellPos::from_f64(glam::DVec3::ZERO).relative_to(scene.origin());
            map.origin += glam::Vec2::new(shift.x, shift.z);
            for c in &mut map.cells {
                c.level += shift.y;
            }
            tracing::info!(
                cells = map.cells.len(),
                blades = map.blades(),
                reach,
                "grass"
            );
            renderer.set_grass(
                &ctx.device,
                &ctx.shaders,
                Some((
                    &map,
                    forge_render::grass::GrassSettings {
                        reach,
                        row,
                        // From the south-west, as the village's prevailing breeze.
                        wind: glam::Vec2::new(0.8, -0.6) * args.grass_wind,
                    },
                )),
            )?;
        }
        // The lamps by ReSTIR DI (D-065), where RTXDI's headers are (`rtxdi-sdk/`) and the device
        // traces rays: with `--street-restir` the street lamps of a scene that has them, every one
        // however far (the owner's option 2 of 2026-10-18, behind a switch until its light has a
        // denoiser), or with `--lamp-restir` every lamp (the comparison with the light lists).
        let streets = args.street_restir
            && running
                .as_mut()
                .is_some_and(|r| r.lamps(0.0).iter().any(forge_render::lamps::Lamp::outside));
        let restir = if !args.lamp_restir && !streets {
            None
        } else if forge_render::LampRestir::available(&ctx.device, &ctx.shaders) {
            let made = forge_render::LampRestir::new(&ctx.device, &ctx.shaders, ctx.extent())?;
            tracing::info!(
                mib = made.bytes() >> 20,
                every = args.lamp_restir,
                "lamps by ReSTIR DI (RTXDI)"
            );
            Some(made)
        } else {
            tracing::warn!(
                "ReSTIR DI needs ray queries and RTXDI's headers in rtxdi-sdk/: the light lists light every lamp"
            );
            None
        };
        // The scene's fog volumes (D-099), from the world frame to the scene's, lit by the lamps
        // and the sun through rays.
        let fog_boxes: Vec<forge_render::FogBox> = running
            .as_ref()
            .filter(|_| !args.no_fog)
            .map_or_else(Vec::new, |running| {
                let offset =
                    forge_render::CellPos::from_f64(glam::DVec3::ZERO).relative_to(scene.origin());
                running
                    .fog_boxes()
                    .into_iter()
                    .map(|b| b.moved(offset))
                    .collect()
            });
        // Its fog everywhere and its lights' scales (D-099), the fog's height to the scene frame.
        let fog_environment = running
            .as_ref()
            .filter(|_| !args.no_fog)
            .and_then(|running| running.fog_environment())
            .map(|mut env| {
                let lift = forge_render::CellPos::from_f64(glam::DVec3::ZERO)
                    .relative_to(scene.origin())
                    .y;
                if let Some(g) = env.global.as_mut() {
                    g.height += lift;
                }
                if let Some(d) = env.distance.as_mut() {
                    d.height += lift;
                }
                env
            });
        let fogged = !fog_boxes.is_empty()
            || fog_environment.is_some_and(|e| {
                e.global.is_some_and(|g| g.density > 0.0) || e.distance.is_some_and(|d| d.active())
            });
        // The scene's lamps of its fog alone (D-099), to the scene frame as its other lamps.
        let fog_lamps: Vec<forge_render::lamps::Lamp> = running
            .as_ref()
            .filter(|_| fogged && !args.no_lamps)
            .map_or_else(Vec::new, |running| {
                let origin = scene.origin();
                running
                    .fog_lamps()
                    .into_iter()
                    .map(|l| forge_render::lamps::Lamp {
                        position: forge_render::CellPos::from_f64(l.position.as_dvec3())
                            .relative_to(origin),
                        ..l
                    })
                    .collect()
            });
        // Lit by the rays where there are any, else by the sun's rings, the lamps' atlas and the
        // cubes (D-108 step 5).
        let fog = if !fogged {
            None
        } else {
            tracing::info!(
                boxes = fog_boxes.len(),
                lamps = fog_lamps.len(),
                global = ?fog_environment.and_then(|e| e.global).map(|g| g.density),
                "fog volumes lit by the lamps (D-099)"
            );
            Some(SceneFog {
                volume: forge_render::FogVolume::new(&ctx.device, &ctx.shaders)?,
                boxes: fog_boxes,
                lamps: fog_lamps,
                environment: fog_environment,
            })
        };
        // Where ReSTIR lights the lamps rather than the light lists (#372): every lamp, or past
        // the nearest.
        renderer.lamp_restir_from =
            (args.lamp_restir && restir.is_some()).then(|| args.lamp_restir_near.unwrap_or(0));
        // #338's check of a cell's record: the house added as one before the first frame.
        if let Some(check) = cell_check.as_mut() {
            let record = forge_render::CellSystems {
                probes: probes.as_mut(),
                glass: glass.as_mut(),
                lamps: &mut check.table,
            }
            .add(&ctx.device, &check.sets)?;
            check.record = Some(record);
        }
        let mut impostor_set = running.as_mut().and_then(|r| r.impostors());
        let impostor_baker = match impostor_set.as_mut() {
            Some(set) if !set.sources.is_empty() => {
                Some(forge_render::impostor::ImpostorBaker::new(
                    &ctx.device,
                    &ctx.shaders,
                    std::mem::take(&mut set.sources),
                )?)
            }
            _ => None,
        };
        let mut gallery = Self {
            barrels,
            walker,
            sand,
            running,
            impostor_baker,
            impostor_kinds: Vec::new(),
            impostor_set,
            impostors: None,
            backdrop: look.backdrop,
            liquid_corner: liquid_setup.as_ref().map_or(Vec3::ZERO, |l| l.corner),
            liquid_log: liquid_setup.as_ref().map_or(60, |l| l.log_every),
            wakes,
            splashes,
            falls,
            wind,
            splash_peak: 0,
            splash_born: 0,
            particles,
            particle_peak: 0,
            particle_born: 0,
            glass,
            holograms,
            glass_check,
            lamp_check,
            cell_check,
            restir,
            fog,
            kept_lamps: Vec::new(),
            // The look's curve waits for the console's variable (`register_vars`), under which
            // `--set` and the files win over it.
            tonemap: args.tonemap.unwrap_or(Tonemap::AgXPunchy),
            look_tonemap: look.tonemap,
            args,
            renderer,
            taa,
            bloom,
            bloom_on,
            atmosphere,
            sky,
            clouds,
            clouds_previous: Mat4::IDENTITY,
            space,
            liquid,
            behind_aa,
            shallow: None,
            shallow_tick: None,
            hasher: std::env::var_os("FORGE_HASH_IMAGES")
                .is_some_and(|v| v != "0")
                .then(|| forge_render::debug_hash::ImageHasher::new(&ctx.device, &ctx.shaders))
                .transpose()?,
            liquid_asked: [None; forge_gpu::FRAMES_IN_FLIGHT],
            liquid_next_log: 0,
            liquid_reset: false,
            liquid_mode,
            dlaa_on: dlaa.is_some(),
            dlaa,
            dlss_mode: forge_render::DlssMode::Dlaa,
            fsr_on: fsr.is_some(),
            fsr,
            fsr_mode: forge_render::FsrMode::NativeAa,
            render_extent: ctx.extent(),
            what_asked: None,
            what_mark: None,
            what_camera: (Vec3::ZERO, Vec3::NEG_Z, 1.0),
            texture_bias: 0.0,
            upscale_bias: 0.0,
            ffx,
            ffx_tried,
            display,
            sun_shadow_on,
            sun_shadows,
            diffuse_denoiser: None,
            diffuse_tried: false,
            lamp_denoiser: None,
            lamp_denoiser_tried: false,
            lamp_denoised: false,
            diffuse_was_on: false,
            surface_cache: None,
            cache_mode: cache_default,
            cache_tried: false,
            cache_was_on: false,
            sharc: None,
            sharc_tried: false,
            sharc_was_on: false,
            nrc: None,
            nrc_tried: false,
            nrc_was_on: false,
            nrc_failed: false,
            probe_ahead: PROBE_AHEAD,
            probe_focus: 0.0,
            view_reach: forge_render::ViewReach::new(&ctx.device, &ctx.shaders)?,
            cube_volumes,
            cubes_given: false,
            screen_gi: None,
            screen_gi_on: false,
            screen_gi_settings: Default::default(),
            screen_gi_extent: ctx.extent(),
            screen_gi_drawn: false,
            screen_gi_failed: false,
            height_light_failed: false,
            reflection_history,
            reflection_motion: true,
            sun_scale,
            sky_light,
            sky_light_share,
            sky_light_white,
            gtao,
            ao_on,
            ao_ignore_nearer: 0.0,
            ao_thin: AO_THIN,
            ao_thin_materials: true,
            ao_contact: AO_CONTACT,
            probes,
            region_check,
            exposure_rooms,
            probes_on,
            probes_live: false,
            probe_debug: 0,
            water,
            sea_time: 0.0,
            sea_time_submitted: 0.0,
            day_time: 0.0,
            sun_cycle: None,
            world_sound: None,
            night,
            environment,
            celestial,
            night_settings,
            night_now: None,
            meter,
            auto_exposure,
            local_exposure,
            local_settings,
            look_metered: look.metered,
            step: 1.0 / 60.0,
            scene,
            camera,
            flags,
            wireframe: false,
            brightness: 0.0,
            vars: None,
            vars_seen: 0,
            frame: 0,
            stats: Vec::new(),
            gpu_ms: Vec::new(),
            title_updates: 0,
            fly_time: 0.0,
            tour,
            tour_time: 0.0,
            title,
            streaming: Vec::new(),
            frame_ms: Vec::new(),
            run_frame_ms: Vec::new(),
            captures_seen: 0,
            capture_frames: 0,
            linear_capture: None,
            last_frame: Instant::now(),
            started: None,
            settled: false,
        };
        if let Some(t) = gallery.args.time_of_day {
            let last = if gallery.night.is_some() { 2.0 } else { 1.0 };
            gallery.set_sun_of_day(t.clamp(0.0, last));
        }
        Ok(gallery)
    }

    /// Whether SHaRC lights the bounce's hits (D-090): under `r.gi.cache sharc` everywhere, under
    /// `auto` only in a scene with rooms, one authored as a room (`CullFlags::INDOORS`) or one
    /// whose probes know its rooms. Without, `sharc_here` answers no at every pixel and nothing
    /// would read its voxels: its passes and 40 MB are spared (0.3 ms at the Bistro's streets).
    fn sharc_wanted(&self) -> bool {
        match self.cache_mode {
            forge_render::settings::GI_CACHE_SHARC => true,
            forge_render::settings::GI_CACHE_AUTO => {
                self.flags.has(CullFlags::INDOORS)
                    || self.probes.as_ref().is_some_and(Probes::has_regions)
            }
            _ => false,
        }
    }

    /// Whether the exposure follows the scene's metered light (`--day`, `--time-of-day`, a look
    /// that asks for it) rather than `--ev100`.
    fn metered(&self) -> bool {
        (self.args.day.is_some() || self.args.time_of_day.is_some() || self.look_metered)
            && !self.args.fixed_exposure
    }

    /// The bloom's share at the hour, of its day's: all of it with the sun 6° up, a quarter
    /// with it 6° down. At night a lit room is many stops over the moonlit street, and a 4 %
    /// bloom made each window a spotlight's glare (the owner, 2026-10-24: "they are house
    /// lights, not spotlights").
    fn night_bloom(&self) -> f32 {
        self.night_now.as_ref().map_or(1.0, |(at, _)| {
            let up = at.sun.y.clamp(-1.0, 1.0).asin().to_degrees();
            let day = ((up + 6.0) / 12.0).clamp(0.0, 1.0);
            let day = day * day * (3.0 - 2.0 * day);
            NIGHT_BLOOM + (1.0 - NIGHT_BLOOM) * day
        })
    }

    /// Local exposure's middle grey (D-067): where the automatic exposure keys the scene, the
    /// night's darkening and the shade kept by day taken off (else it lifts them back).
    fn local_middle(&self) -> f32 {
        let darker = if self.metered() {
            self.auto_exposure.night_offset + self.auto_exposure.shade_offset
        } else {
            0.0
        };
        forge_render::local_exposure::middle_grey(self.auto_exposure.compensation, darker)
    }

    /// `--day` (issue #57): the sun at `t` of the cycle (0 sunrise, 0.5 noon, 1 sunset, 1.5
    /// midnight). It rises from 4° below the eastern horizon to 70° in the south and sets in the
    /// west, and its colour is the sunlight through the air. With the night (D-046), the key
    /// light goes to the Moon once the sun is down: its direction, colour and illuminance take
    /// the sun's fields, which are then per unit of the frame's reference illuminance. An
    /// environment map keeps the sun its photograph holds (D-084): the hour moves nothing.
    fn set_sun_of_day(&mut self, t: f32) {
        self.sun_cycle = Some(t);
        if self.environment.is_some() {
            return;
        }
        let sun_illuminance = forge_render::starfield::SUN_ILLUMINANCE_1AU;
        let sky = self.celestial.at(t, sun_illuminance);
        let params = &self.atmosphere.params;
        let through = |direction: Vec3| {
            Vec3::from(params.transmittance(
                Vec3::new(0.0, params.bottom_radius + 0.05, 0.0),
                direction,
                64,
            ))
        };
        if self.night.is_none() {
            self.renderer.sun_dir = sky.sun;
            self.renderer.sun_color = through(sky.sun);
            return;
        }
        let lights = forge_render::night::NightLights::new(&sky, sun_illuminance);
        self.renderer.sun_dir = lights.key;
        self.renderer.sun_illuminance = lights.reference;
        // `--moon-fill`: no direct moonlight (the fill is in the sky's light instead); `--moonless`,
        // none at all.
        let direct = if (self.night_settings.moon_fill || self.night_settings.moonless)
            && !lights.key_is_sun
        {
            0.0
        } else {
            lights.key_weight
        };
        self.renderer.sun_color = through(lights.key) * direct;
        // The disc's softness, unless Z made the shadows hard.
        if self.renderer.sun_angular_radius > 0.0 {
            self.renderer.sun_angular_radius = lights.key_radius * self.sun_scale;
        }
        self.night_now = Some((sky, lights));
    }

    /// Where the camera stands in the world: the scene's origin (`--origin`, issue #93) and its
    /// position in the scene.
    fn camera_position(&self) -> forge_render::CellPos {
        self.scene.origin().offset(self.camera.position)
    }

    fn cull_camera(&self, aspect: f32) -> CullCamera {
        CullCamera::new(
            self.camera.view_rotation(),
            self.camera.projection(aspect),
            self.camera_position(),
            self.camera.near,
        )
    }
}

impl Gallery {
    /// Draws the scene at the size the anti-aliasing wants for an `output` of that many pixels
    /// (#377, as the asteroids do): the output's for DLAA, FSR's native AA or none, the
    /// upscaler's input size in its modes. What is drawn at that size follows it (`all`: a new
    /// output, so also when the size stays), with the jitter's sequence and the textures' bias
    /// to match. The device must be idle.
    pub(crate) fn fit_upscaler(
        &mut self,
        output: forge_gpu::vk::Extent2D,
        all: bool,
    ) -> Result<()> {
        if let Some(dlss) = &mut self.dlaa {
            dlss.configure(self.dlss_mode, output)?;
        }
        if let Some(fsr) = &mut self.fsr {
            fsr.configure(self.fsr_mode, output)?;
        }
        // AMD's DLLs size the render as Forge's FSR does (`fsr::render_extent`).
        if let Some(ffx) = &mut self.ffx {
            ffx.configure(self.fsr_mode, output)?;
        }
        let render = match (&self.dlaa, &self.fsr) {
            // DLAA draws at the output's size: Streamline is asked only in DLSS's modes.
            (Some(dlss), _) if self.dlaa_on && self.dlss_mode != forge_render::DlssMode::Dlaa => {
                dlss.render_extent()?
            }
            (Some(_), _) if self.dlaa_on => output,
            (_, Some(fsr)) if self.fsr_on => fsr.render_extent(),
            _ => output,
        };
        if all || render != self.render_extent {
            self.renderer.resize(render)?;
            self.taa.resize(render)?;
            for denoiser in &mut self.sun_shadows {
                denoiser.resize(render)?;
            }
            if let Some(denoiser) = &mut self.diffuse_denoiser {
                denoiser.resize(render)?;
            }
            if let Some(denoiser) = &mut self.lamp_denoiser {
                denoiser.resize(render)?;
            }
            self.reflection_history.resize(render)?;
            self.screen_gi = None;
            self.screen_gi_extent = render;
            // The light from the heights is made again at the new size (`apply_vars`).
            self.renderer.release_height_light();
            // The tank's water's FSR anti-aliases the scene behind it at the scene's size.
            if let Some(behind) = &mut self.behind_aa {
                behind.configure(forge_render::FsrMode::NativeAa, render)?;
            }
            self.render_extent = render;
        }
        self.taa.jitter_phases = forge_render::taa::jitter_phases(render, output);
        self.taa.reset_history();
        // Drawn smaller, the textures keep the output's detail (D-070).
        self.upscale_bias = if render.width < output.width {
            (render.width as f32 / output.width as f32).log2()
        } else {
            0.0
        };
        self.renderer.texture_lod_bias = self.texture_bias + self.upscale_bias;
        Ok(())
    }
}

impl Gallery {
    /// `scene.what`'s answer for one pixel (#409): what the renderer read there, where that is
    /// in the scene's metres (as `--view` counts them), and the scene's own name for it.
    fn describe_pick(&self, ctx: &Context, picked: &forge_render::Picked) -> String {
        let size = ctx.swapchain.extent();
        let (width, height) = (size.width.max(1) as f32, size.height.max(1) as f32);
        let pixel = format!(
            "pixel {:.0}, {:.0}",
            picked.at.x * width,
            picked.at.y * height
        );
        // The point the pixel's ray meets, from the camera the pixel was asked under.
        let (eye, forward, fov_y) = self.what_camera;
        let point = |distance: f32| {
            let right = forward.cross(Vec3::Y).normalize_or_zero();
            let up = right.cross(forward);
            let tan = (0.5 * fov_y).tan();
            let ndc = picked.at * 2.0 - Vec2::ONE;
            let ray = (forward + right * (ndc.x * tan * width / height) - up * (ndc.y * tan))
                .normalize_or_zero();
            let at = eye + ray * distance;
            format!(
                "{distance:.1} m away, at {:.1}, {:.1}, {:.1}",
                at.x, at.y, at.z
            )
        };
        match picked.what {
            forge_render::PickedWhat::Nothing => format!("{pixel}: no surface (the sky)"),
            forge_render::PickedWhat::Grass { distance } => {
                format!("{pixel}: a grass blade, {}", point(distance))
            }
            forge_render::PickedWhat::Instance(i) => {
                let name = self
                    .running
                    .as_ref()
                    .and_then(|r| r.describe(&i))
                    .map_or(String::new(), |n| format!(": {n}"));
                format!(
                    "{pixel}: instance {}, mesh {}, material row {} (section {}), detail level \
                     {}, {}{name}",
                    i.instance,
                    i.mesh,
                    i.material,
                    i.section,
                    i.lod_level,
                    point(i.distance)
                )
            }
        }
    }
}

impl Demo for Gallery {
    fn networked(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.networked())
    }

    fn resized(&mut self, ctx: &mut Context) -> Result<()> {
        self.fit_upscaler(ctx.extent(), true)
    }

    fn key_pressed(&mut self, _ctx: &mut Context, code: KeyCode) {
        // The game's keys only (D-069's key map): the developer's switches are settings and
        // commands the console sets, on the keys the owner binds. The scene's first (#216):
        // Space, X, Enter and C in the physics lab. An Enter it takes starts it over, the tank's
        // water too: seeded again, the tick that puts the gate back skipped.
        if let Some(running) = &mut self.running
            && running.key_pressed(code, &self.camera)
        {
            if code == KeyCode::Enter {
                self.liquid_reset = true;
            }
            return;
        }
        match code {
            // Space: on the island, the walker jumps (#196).
            KeyCode::Space => {
                if let Some(walker) = &mut self.walker {
                    walker.jump();
                }
            }
            // The island's walker (#196): on the ground under the camera, or gone and the camera
            // free again where it is.
            KeyCode::Enter if self.args.island.is_some() => {
                self.walker = match self.walker.take() {
                    Some(_) => None,
                    None => {
                        let layers = self.sand.as_ref().map(island_sand::SandWindow::layers);
                        island_walk::Walker::new(island_drawn(), self.camera.position, layers)
                            .inspect_err(|e| tracing::warn!("the walker: {e}"))
                            .ok()
                    }
                };
            }
            _ => {}
        }
    }

    fn register(&mut self, ctx: &mut Context) {
        self.register_vars(&mut ctx.settings);
        ctx.settings.add_command(
            "camera.where",
            "",
            "Where the camera is, as --view takes it: to start a run where something was seen \
             (F9 before D-069).",
            false,
        );
        ctx.settings.add_command(
            "scene.what",
            "[x y]",
            "What the pixel at x, y of the picture shows (its centre without them): the instance, \
             its mesh, its material row and the scene's own name for it, a few frames later, \
             here and in the log. Decals, glass, holograms, particles and water are not seen: \
             such a pixel names the surface behind.",
            false,
        );
    }

    fn command(
        &mut self,
        ctx: &mut Context,
        name: &str,
        args: &[String],
    ) -> Option<std::result::Result<String, String>> {
        match name {
            "camera.where" => {
                let (p, c) = (self.camera.position, &self.camera);
                let view = format!(
                    "--view={:.2},{:.2},{:.2},{:.1},{:.1}",
                    p.x,
                    p.y,
                    p.z,
                    c.yaw.to_degrees(),
                    c.pitch.to_degrees()
                );
                tracing::info!("the view: {view}");
                Some(Ok(view))
            }
            "scene.what" => {
                let size = ctx.swapchain.extent();
                let (width, height) = (size.width.max(1) as f32, size.height.max(1) as f32);
                let at = match args {
                    [] => Vec2::splat(0.5),
                    [x, y] => match (x.parse::<f32>(), y.parse::<f32>()) {
                        (Ok(x), Ok(y)) => Vec2::new(x / width, y / height),
                        _ => return Some(Err("scene.what [x y]: two numbers, in pixels".into())),
                    },
                    _ => return Some(Err("scene.what [x y]: a pixel, or nothing".into())),
                };
                self.what_asked = Some(vec![at]);
                self.what_mark = Some((at, Instant::now()));
                Some(Ok(format!(
                    "looking at pixel {:.0}, {:.0} of {width:.0} x {height:.0}",
                    at.x * width,
                    at.y * height
                )))
            }
            _ => None,
        }
    }

    fn update(&mut self, ctx: &mut Context, input: &Input, dt: f32) {
        // The settings changed since the last frame: the console's, the bound keys', and at the
        // first frame those forge.cfg and --set gave (D-069).
        self.apply_vars(ctx);
        // The impostors' bakes first (D-075 step 4): the run waits, its clock still.
        ctx.preparing = self.impostor_baker.is_some();
        if ctx.preparing {
            return;
        }
        let now = Instant::now();
        let ms = (now - self.last_frame).as_secs_f64() * 1e3;
        self.last_frame = now;
        // A frame that saved a capture waited for the GPU and wrote a PNG: not the demo's time.
        let captured = ctx.captures_written != self.captures_seen;
        self.captures_seen = ctx.captures_written;
        if self.frame > 0 && captured {
            self.capture_frames += 1;
        } else if self.frame > 0 {
            self.frame_ms.push(ms);
            self.run_frame_ms.push(ms);
        }
        // Behind the game's menu a solo game holds (#352): no step, fixed or not.
        let fixed = self.args.fixed_step && !ctx.paused;
        self.step = if fixed { 1.0 / self.args.step_hz } else { dt };
        self.sea_time = match self.args.sea_time {
            Some(still) => still,
            None => self.sea_time + f64::from(self.step),
        };
        // The scene's update (#216): the physics lab's commands from the keys, and its ticks.
        if let Some(running) = &mut self.running
            && let Some(time) =
                running.update(&self.args, input, &self.camera, self.frame, dt, self.step)
        {
            self.sea_time = time;
        }
        // The island's walker (#196), as the playground's player walks.
        if let Some(walker) = &mut self.walker {
            walker.walk(wished_walk(&self.args, self.camera.yaw, input));
            walker.advance(f64::from(dt), fixed);
        }
        if let Some(length) = self.args.day {
            self.day_time += self.step;
            // A day, then with the night (D-046) a night as long.
            let cycle = if self.night.is_some() { 2.0 } else { 1.0 };
            self.set_sun_of_day((self.day_time / length.max(1.0)).rem_euclid(cycle));
        }
        if let Some(tour) = &self.tour {
            self.tour_time += if fixed { 1.0 / 60.0 } else { dt };
            tour.place(&mut self.camera, self.tour_time);
        } else if self.args.fly {
            // Counter-clockwise seen from above, facing along the path, a little down.
            const RADIUS: f32 = 1400.0;
            const SPEED: f32 = 300.0;
            self.fly_time += if fixed { 1.0 / 60.0 } else { dt };
            let angle = self.fly_time * SPEED / RADIUS;
            self.camera.position = Vec3::new(angle.sin() * RADIUS, 140.0, angle.cos() * RADIUS);
            self.camera.yaw = angle - std::f32::consts::FRAC_PI_2;
            self.camera.pitch = -0.15;
        } else if let Some(speed) = self.args.dolly {
            let step = if fixed { 1.0 / 60.0 } else { dt };
            self.camera.position += self.camera.forward() * speed * step;
        } else if let Some(speed) = self.args.pan {
            let step = if fixed { 1.0 / 60.0 } else { dt };
            let right = self.camera.forward().cross(Vec3::Y).normalize_or_zero();
            self.camera.position += right * speed * step;
        } else if let Some(rate) = self.args.yaw_rate {
            let step = if fixed { 1.0 / 60.0 } else { dt };
            self.camera.yaw -= rate.to_radians() * step;
        } else if self.args.orbit {
            // Deterministic per frame (not per second) so captures at a frame index match.
            let angle = self.frame as f32 * 0.004;
            let (radius, height, pitch) = if self.args.gallery {
                (230.0 - (self.frame as f32 * 0.1).min(120.0), 45.0, -0.22)
            } else {
                (1500.0, 160.0, -0.12)
            };
            self.camera.position = Vec3::new(angle.sin() * radius, height, angle.cos() * radius);
            self.camera.yaw = angle;
            self.camera.pitch = pitch;
        } else if let Some(feet) = self
            .running
            .as_mut()
            .and_then(|r| r.player())
            .or_else(|| self.walker.as_ref().map(|w| w.feet().as_vec3()))
        {
            // The playground (#139) and the island's walker (#196): the right mouse button turns
            // the view round the player, the camera 5 m behind its head along the view; on the
            // island, kept over the ground behind it.
            if input.looking {
                let s = self.camera.sensitivity;
                self.camera.yaw -= input.mouse_delta.0 * s;
                self.camera.pitch = (self.camera.pitch - input.mouse_delta.1 * s).clamp(-1.2, 0.5);
            }
            let head = feet + Vec3::new(0.0, 1.6, 0.0);
            self.camera.position = head - self.camera.forward() * 5.0;
            if let Some(walker) = &self.walker {
                let p = self.camera.position;
                let ground = walker.ground_at(f64::from(p.x), f64::from(p.z)) as f32;
                self.camera.position.y = p.y.max(ground + 0.3);
            }
        } else {
            self.camera.update(input, dt);
        }
        // The camera behind the vehicle the scene follows (C in the physics lab, #138).
        if let Some(running) = &mut self.running {
            running.follow(&mut self.camera);
        }
        // `scene.what`'s mark (#409): four ticks round the pixel it looked at, for two seconds.
        if let Some((at, since)) = self.what_mark {
            if since.elapsed().as_secs_f32() < 2.0 {
                let e = ctx.swapchain.extent();
                let (x, y) = (at.x * e.width as f32, at.y * e.height as f32);
                for rect in [
                    [x - 10.0, y - 1.0, x - 3.0, y + 1.0],
                    [x + 3.0, y - 1.0, x + 10.0, y + 1.0],
                    [x - 1.0, y - 10.0, x + 1.0, y - 3.0],
                    [x - 1.0, y + 3.0, x + 1.0, y + 10.0],
                ] {
                    ctx.hud
                        .push(forge_app::hud::HudQuad::solid(rect, [1.0, 0.15, 0.9, 0.9]));
                }
            } else {
                self.what_mark = None;
            }
        }
        // `--hud-test` (#328): a 2× lens and a crosshair at the window's middle, and a translucent
        // panel; the lens glints as with a sun above the window's top right.
        if self.args.hud_test {
            let e = ctx.swapchain.extent();
            let (cx, cy) = (e.width as f32 * 0.5, e.height as f32 * 0.5);
            let mut lens = forge_app::hud::HudMagnifier::new([cx, cy], 140.0, 2.0);
            lens.glint = 0.8;
            lens.glint_towards = [e.width as f32, -200.0];
            ctx.magnifier = Some(lens);
            let white = [1.0, 1.0, 1.0, 0.9];
            ctx.hud.push(forge_app::hud::HudQuad::solid(
                [40.0, e.height as f32 - 120.0, 360.0, e.height as f32 - 40.0],
                [0.02, 0.02, 0.03, 0.55],
            ));
            ctx.hud.push(forge_app::hud::HudQuad::solid(
                [cx - 12.0, cy - 1.0, cx + 12.0, cy + 1.0],
                white,
            ));
            ctx.hud.push(forge_app::hud::HudQuad::solid(
                [cx - 1.0, cy - 12.0, cx + 1.0, cy + 12.0],
                white,
            ));
        }
        // The scene's lines on the HUD (a mission's objective, #287): at the window's top left,
        // on a dark band, a line each.
        let lines = self
            .running
            .as_ref()
            .map(|r| r.hud_lines())
            .unwrap_or_default();
        if !lines.is_empty() {
            let px = (ctx.hud_size()[1] / 40.0).clamp(14.0, 30.0);
            let (pad, step) = (px * 0.6, px * 1.5);
            let widest = lines
                .iter()
                .map(|l| ctx.hud_text_width(px, l))
                .fold(0.0, f32::max);
            let top = pad * 2.0;
            ctx.hud.push(forge_app::hud::HudQuad::solid(
                [
                    pad,
                    top,
                    pad * 3.0 + widest,
                    top + pad + step * lines.len() as f32,
                ],
                [0.01, 0.012, 0.015, 0.6],
            ));
            for (k, line) in lines.iter().enumerate() {
                let at = [pad * 2.0, top + pad * 0.5 + step * k as f32];
                ctx.hud_text(at, px, [0.95, 0.95, 0.95, 1.0], line);
            }
        }
        // The world's sound (#318), where the shell opened the device: the ambience at the
        // sun's hour (mid-afternoon when nothing sets it), the player's steps, the scene's own.
        if let Some(sound) = ctx.sound.as_mut() {
            let hour = self.sun_cycle.map_or(15.0, world_sound::hour_of_cycle);
            let running = self.running.as_ref();
            let world = self.world_sound.get_or_insert_with(|| {
                let bird_mix = running.and_then(|r| r.bird_mix());
                let perches = running.map(|r| r.dove_perches()).unwrap_or_default();
                world_sound::WorldSound::start(sound, hour, bird_mix, &perches)
            });
            world.set_habitat(
                self.running
                    .as_ref()
                    .and_then(|r| r.habitat(self.camera.position)),
            );
            let footing = self.running.as_ref().and_then(|r| r.footing()).or_else(|| {
                // A scenario's player on stone; the island's walker on its ground's row (D-007).
                let stone = forge_audio::Surface::Stone;
                self.running
                    .as_mut()
                    .and_then(|r| r.player())
                    .map(|f| (f, stone))
                    .or_else(|| {
                        self.walker
                            .as_ref()
                            .map(|w| (w.feet().as_vec3(), w.surface().unwrap_or(stone)))
                    })
            });
            world.update(
                sound,
                &self.camera,
                footing.map(|f| f.0),
                footing.map_or(forge_audio::Surface::Stone, |f| f.1),
                hour,
                dt,
            );
            if let Some(running) = &mut self.running {
                running.sounds(sound, self.camera.position);
            }
        }
        self.frame += 1;
    }

    fn render<'f>(&'f mut self, ctx: &mut Context, frame: &mut FrameInfo<'f>) -> Result<()> {
        // D-088's diffuse bounce denoiser, the first time `r.gi.trace` asks for it; its history
        // starts over when the bounce turns back on.
        if self.renderer.gi_trace && !self.diffuse_tried {
            self.diffuse_tried = true;
            match forge_render::DiffuseDenoiser::reblur(&ctx.device, &nrd_dir(), self.render_extent)
            {
                Ok(denoiser) => self.diffuse_denoiser = Some(denoiser),
                Err(error) => {
                    tracing::info!(%error, "no NRD: no diffuse bounce, the probes light alone")
                }
            }
        }
        if self.renderer.gi_trace
            && !self.diffuse_was_on
            && let Some(denoiser) = &mut self.diffuse_denoiser
        {
            denoiser.reset_history();
        }
        // D-088's surface cache, the first time `r.gi.cache` asks for it.
        if self.renderer.gi_trace
            && self.cache_mode == forge_render::settings::GI_CACHE_PORT
            && !self.cache_tried
        {
            self.cache_tried = true;
            if ctx.device.features().ray_query {
                match forge_render::SurfaceCache::new(&ctx.device, &ctx.shaders) {
                    Ok(cache) => self.surface_cache = Some(cache),
                    Err(error) => {
                        tracing::warn!(%error, "no surface cache: the probes' light at the hits")
                    }
                }
            }
        }
        if !self.cache_was_on
            && let Some(cache) = &mut self.surface_cache
        {
            cache.reset();
        }
        let sharc_wanted = self.sharc_wanted();
        if self.renderer.gi_trace && sharc_wanted && !self.sharc_tried {
            self.sharc_tried = true;
            if !forge_render::Sharc::available(&ctx.device, &ctx.shaders) {
                tracing::warn!(
                    "no SHaRC (its headers in sharc-sdk/, 16-bit storage, 64-bit atomics): the \
                     probes' light at the hits"
                );
            } else {
                match forge_render::Sharc::new(&ctx.device, &ctx.shaders) {
                    Ok(sharc) => self.sharc = Some(sharc),
                    Err(error) => {
                        tracing::warn!(%error, "no SHaRC: the probes' light at the hits")
                    }
                }
            }
        }
        if !self.sharc_was_on
            && let Some(sharc) = &mut self.sharc
        {
            sharc.reset();
        }
        let nrc_wanted = self.cache_mode == forge_render::settings::GI_CACHE_NRC;
        if self.renderer.gi_trace && nrc_wanted && !self.nrc_tried {
            self.nrc_tried = true;
            if !forge_render::NrcCache::available(&ctx.device, &ctx.shaders) {
                tracing::warn!(
                    "no NRC (its headers in nrc-sdk/, an NVIDIA GPU with its extensions): the \
                     probes' light at the hits"
                );
            } else {
                match forge_render::NrcCache::new(&ctx.device, &ctx.shaders, &forge_app::nrc_dir())
                {
                    Ok(nrc) => self.nrc = Some(nrc),
                    Err(error) => {
                        tracing::warn!(%error, "no NRC: the probes' light at the hits")
                    }
                }
            }
        }
        if std::mem::take(&mut self.nrc_failed) {
            self.nrc = None;
        }
        if !self.nrc_was_on
            && let Some(nrc) = &mut self.nrc
        {
            nrc.reset();
        }
        // The last frame's linear capture, its copy finished once the device is idle.
        if let Some(capture) = self.linear_capture.take() {
            ctx.device.wait_idle();
            capture.save()?;
        }
        // AMD's FSR DLLs refused a frame (an AMD card the path was never tested on, #67):
        // Forge's FSR 3.1 from now on, their context dropped once no frame uses it.
        if self
            .ffx
            .as_ref()
            .is_some_and(forge_render::FfxUpscaler::failed)
        {
            ctx.device.wait_idle();
            self.ffx = None;
            self.taa.reset_history();
            if let Some(fsr) = self.fsr.as_mut() {
                fsr.reset_history();
            }
        }
        // The bloom's share at the hour (the night as the last frame left it).
        let bloom_share = self.taa.bloom_strength
            * self.night_bloom()
            * if self.bloom.highlights.is_some() {
                -1.0
            } else {
                1.0
            };
        // The impostors' bakes (D-075 step 4) before the scene is drawn: a frame of each bake a
        // frame (`Context::preparing`: they do not count), the screen black (an interactive
        // run's loading screen over it, counting the kinds handed back); each bake's
        // atlases written with `--impostor-bake`, then the impostors made of them.
        if let Some(baker) = self.impostor_baker.as_mut() {
            if let Some((name, bake)) = baker.poll(&ctx.device)? {
                if let (Some(dir), Some(atlases)) = (&self.args.impostor_bake, bake.take()) {
                    forge_render::impostor::ImpostorBake::write_png(&atlases, dir, &name)?;
                    tracing::info!(name, dir = %dir.display(), "an impostor's atlases written");
                    // D-120's step 1 (#449): what share of its square the kind's pixels need
                    // and what rows or a polygon fitted to them would draw, a line a kind in
                    // `bands.csv` beside the atlases.
                    let shares = forge_render::impostor::bands::band_shares(&atlases);
                    write_band_shares(dir, &name, &shares)?;
                    tracing::info!(
                        name,
                        covered = shares.covered,
                        rows8_frame = shares.own[1].rows8,
                        rows8_triangle = shares.triangle[1].rows8,
                        rows8_around = shares.around[1].rows8,
                        "an impostor's square: what 8 rows would draw of it at level 1"
                    );
                }
                let set = self.impostor_set.as_ref().expect("the bakes' set");
                self.impostor_kinds
                    .push(bake.into_kind(set.fade_px, set.fade_band));
            }
            if baker.is_done() {
                let (cached, baked) = baker.counts();
                self.impostor_baker = None;
                let set = self.impostor_set.take().expect("the bakes' set");
                let kinds = std::mem::take(&mut self.impostor_kinds);
                if !set.instances.is_empty() {
                    tracing::info!(
                        kinds = kinds.len(),
                        cached,
                        baked,
                        instances = set.instances.len(),
                        "impostors baked"
                    );
                    self.impostors = Some(forge_render::impostor::Impostors::new(
                        &ctx.device,
                        &ctx.shaders,
                        kinds,
                        &set.instances,
                        set.sun_through_crowns,
                    )?);
                }
            }
        }
        // A frame the update held (the last bake's too, handed back above): still uncounted, so
        // no scene in it (DLSS numbers its frames by the counted ones).
        if ctx.preparing {
            if let Some(baker) = self.impostor_baker.as_ref() {
                baker.record(&mut frame.graph, frame.slot)?;
            }
            let (target, extent) = (frame.target, ctx.extent());
            frame
                .graph
                .pass("impostor/wait")
                .image(target, forge_gpu::ImageAccess::ColorAttachment)
                .run(move |resources, commands| {
                    use forge_gpu::vk;
                    let attachment = [vk::RenderingAttachmentInfo::default()
                        .image_view(resources.view(target))
                        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .load_op(vk::AttachmentLoadOp::CLEAR)
                        .store_op(vk::AttachmentStoreOp::STORE)
                        .clear_value(vk::ClearValue::default())];
                    let info = vk::RenderingInfo::default()
                        .render_area(vk::Rect2D {
                            offset: vk::Offset2D::default(),
                            extent,
                        })
                        .layer_count(1)
                        .color_attachments(&attachment);
                    commands.begin_rendering(&info);
                    commands.end_rendering();
                    Ok(())
                });
            return Ok(());
        }
        // In space, on the tank's bench and in the sharpness room (#159), no sky light: a constant
        // fill. The bench's card in place of the sky.
        let in_space = self.backdrop != Backdrop::Sky;
        let card = match self.backdrop {
            Backdrop::Card(card) => Some(card),
            _ => None,
        };
        // The target's format and the HDR settings (issue #94).
        let hdr = HdrOutput::new(ctx.output.peak, ctx.output.scene_stops, ctx.output.ui_white);
        // The display pass follows the output: F2's HDR switch reaches it.
        self.display
            .set_output(&ctx.shaders, ctx.output.format, hdr)?;
        // `FORGE_HASH_IMAGES=1` (#161): hashes of the clouds, the scene and the resolved image each
        // frame, logged when their slot comes back, to find where two runs part without the
        // waits that hide a race.
        let hasher = self.hasher.as_ref();
        if let Some(h) = hasher {
            let hashes = h.take(frame.slot);
            if !hashes.is_empty() {
                tracing::info!(frame = ctx.frames_rendered, ?hashes, "image hashes");
            }
            // `FORGE_HASH_PROBES=PATH` (#439): a hash per probe of the irradiance atlas (a probe's
            // map is one 8 × 8 tile), appended frame after frame: `cmp -l` of two runs' files
            // gives the first frame and the probes that part.
            let tiles = h.take_tiles(frame.slot);
            if let Some(path) = std::env::var_os("FORGE_HASH_PROBES")
                && !tiles.is_empty()
            {
                use std::io::Write;
                let bytes: Vec<u8> = tiles.iter().flat_map(|w| w.to_le_bytes()).collect();
                let written = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .and_then(|mut file| file.write_all(&bytes));
                if let Err(e) = written {
                    tracing::warn!("FORGE_HASH_PROBES: {e}");
                }
            }
            h.begin(&mut frame.graph, frame.slot);
        }
        // `scene.what`, `--what` (#409): the pixels asked about go to the renderer, and the
        // answers of a few frames ago to the console and the log.
        if !self.args.what.is_empty() && ctx.frames_rendered == self.args.capture_frame {
            let size = ctx.swapchain.extent();
            let (width, height) = (size.width.max(1) as f32, size.height.max(1) as f32);
            let (pairs, odd) = self.args.what.as_chunks::<2>();
            if !odd.is_empty() || pairs.len() > forge_render::MAX_PICKS {
                tracing::warn!(
                    values = self.args.what.len(),
                    "--what takes x,y pairs, {} at most: the rest is left out",
                    forge_render::MAX_PICKS
                );
            }
            if self
                .args
                .frames
                .is_some_and(|n| n < self.args.capture_frame + 3)
            {
                tracing::warn!(
                    "--what answers two frames after --capture-frame: this run ends before \
                     (--frames at least {})",
                    self.args.capture_frame + 3
                );
            }
            self.what_asked = Some(
                pairs
                    .iter()
                    .map(|p| Vec2::new(p[0] / width, p[1] / height))
                    .collect(),
            );
        }
        if let Some(at) = self.what_asked.take().filter(|at| !at.is_empty()) {
            self.renderer.enable_picking(&ctx.device, &ctx.shaders)?;
            self.renderer.request_picks(&at);
            self.what_camera = (
                self.camera.position,
                self.camera.forward(),
                self.camera.fov_y,
            );
        }
        let stats = self.renderer.begin_frame(frame.slot, &mut self.scene)?;
        // After the slot's last frame was read: an answer waits no frame more than it must.
        let picks = self.renderer.take_picks();
        if let Some(stats) = stats {
            self.stats.push(stats);
            if let Some(ms) = frame.slot.previous_gpu_ms {
                self.gpu_ms.push(ms);
            }
        }
        for picked in picks.into_iter().flatten() {
            let line = self.describe_pick(ctx, &picked);
            tracing::info!("{line}");
            ctx.notes.push(line);
        }
        if let Some(streaming) = self.scene.streaming() {
            let started = *self.started.get_or_insert_with(Instant::now);
            if self.frame > 8 && streaming.wanted == 0 && streaming.reading == 0 && !self.settled {
                self.settled = true;
                tracing::info!(
                    frame = self.frame,
                    ms = started.elapsed().as_millis(),
                    resident = streaming.resident,
                    "streaming settled"
                );
            }
            ctx.profile.counter(streaming.line());
            self.streaming.push(streaming);
        }
        if let Some(last) = self.stats.last() {
            ctx.profile.counter(format!(
                "drawn through {}: {} instances{}{}, {:.0} k + {:.0} k clusters, {:.2} M triangles, {:.0} k occluded{}; LOD {} at {:.2} px",
                self.renderer.path().name(),
                last.instances_visible,
                last.hidden_note(),
                last.cells_note(),
                f64::from(last.meshlets_pass1) / 1e3,
                f64::from(last.meshlets_pass2) / 1e3,
                f64::from(last.triangles) / 1e6,
                f64::from(last.occluded) / 1e3,
                last.overflow_note(),
                if self.flags.has(CullFlags::LOD) { "on" } else { "off" },
                self.args.lod_error,
            ));
            ctx.profile.counter(last.software_line(self.args.sw_raster));
        }
        ctx.profile
            .counter(self.local_settings.line(self.local_middle()));
        if self.frame == 30 {
            // The sky's light once it has been computed, per unit of the sun's illuminance
            // above the air (issue #47): what a roof, a floor and the walls facing towards and
            // away from the sun receive from the sky and the ground, beside the sun's own on
            // the roof.
            let c = self.sky.read_irradiance(&ctx.device)?;
            let sun = self.renderer.sun_dir.normalize();
            let flat = Vec3::new(sun.x, 0.0, sun.z).normalize_or(Vec3::X);
            let luma = |e: Vec3| e.dot(Vec3::new(0.2126, 0.7152, 0.0722));
            let e = |n: Vec3| luma(sh_irradiance(&c, n));
            tracing::info!(
                roof = %format_args!("{:.3}", e(Vec3::Y)),
                floor = %format_args!("{:.3}", e(-Vec3::Y)),
                wall_to_sun = %format_args!("{:.3}", e(flat)),
                wall_away = %format_args!("{:.3}", e(-flat)),
                sun_on_roof = %format_args!("{:.3}", luma(self.renderer.sun_color) * sun.y),
                "sky light, per unit of sun illuminance"
            );
            // The open daylight's key (`AutoExposure::daylight`): level ground's light from the
            // sun and the sky, seen at [`DAYLIGHT_KEY`] of it. Read once: the hour's light.
            let ground = luma(self.renderer.sun_color) * sun.y.max(0.0) + e(Vec3::Y);
            self.auto_exposure.daylight =
                Some(DAYLIGHT_KEY * self.renderer.sun_illuminance * ground / std::f32::consts::PI);
            if let Some((at, lights)) = &self.night_now {
                // The night (D-046): which light is the key, what the sky is per unit of, the
                // exposure it is seen at.
                tracing::info!(
                    key = if lights.key_is_sun { "sun" } else { "moon" },
                    sun_elevation = %format_args!("{:.1}", at.sun.y.asin().to_degrees()),
                    moon_elevation = %format_args!("{:.1}", at.moon.y.asin().to_degrees()),
                    moon_lux = %format_args!("{:.3}", at.moon_illuminance),
                    reference_lux = %format_args!("{:.4}", lights.reference),
                    second_weight = %format_args!("{:.3e}", lights.second_weight),
                    ev100 = %format_args!("{:.2}", self.auto_exposure.ev100),
                    "night"
                );
            }
            if self.clouds.is_some() && !self.args.no_cloud_light {
                // The same with the clouds in the sky (#163).
                let c = self.sky.read_irradiance_with_clouds(&ctx.device)?;
                let e = |n: Vec3| luma(sh_irradiance(&c, n));
                tracing::info!(
                    roof = %format_args!("{:.3}", e(Vec3::Y)),
                    floor = %format_args!("{:.3}", e(-Vec3::Y)),
                    wall_to_sun = %format_args!("{:.3}", e(flat)),
                    wall_away = %format_args!("{:.3}", e(-flat)),
                    "sky light with the clouds, per unit of sun illuminance"
                );
            }
        }
        if self.frame == 120
            && let Some((water, _, oceans)) = &self.water
        {
            water_check(&ctx.device, water, oceans, self.sea_time_submitted)?;
        }
        if self.frame == 120 {
            // What the probes found around the camera (issue #53): per cascade, the probes that
            // light something, and how many of those moved off their cell's centre.
            if let Some(probes) = self.probes.as_ref().filter(|_| self.probes_live) {
                let states = probes.read_states(&ctx.device)?;
                let per = states.len() / probes.params().cascades as usize;
                let (active, moved): (Vec<usize>, Vec<usize>) = states
                    .chunks(per)
                    .map(|c| {
                        // Active (0) or active again (2); not inactive (1) or retired (3, D-078).
                        let on: Vec<_> = c.iter().filter(|s| s[3] % 2.0 == 0.0).collect();
                        let moved = on
                            .iter()
                            .filter(|s| Vec3::from_slice(&s[..3]).length() > 0.01)
                            .count();
                        (on.len(), moved)
                    })
                    .unzip();
                // Probes still settling (age at most 8: new, or woken by a mover, #79).
                let young: Vec<usize> = states
                    .chunks(per)
                    .map(|c| c.iter().filter(|s| (s[3] / 4.0).floor() <= 8.0).count())
                    .collect();
                // Retired in rooms their own grids light (D-078).
                let retired: Vec<usize> = states
                    .chunks(per)
                    .map(|c| c.iter().filter(|s| s[3] % 4.0 == 3.0).count())
                    .collect();
                tracing::info!(
                    per_cascade = per,
                    ?active,
                    ?moved,
                    ?young,
                    ?retired,
                    "probes lighting something"
                );
                // The rooms' own grids (D-078): how many, their probes, how many fully faded in.
                let grids = probes.room_grids();
                if !grids.is_empty() {
                    tracing::info!(
                        grids = grids.len(),
                        probes = grids.iter().map(|g| g.1).sum::<u32>(),
                        faded_in = grids.iter().filter(|g| g.2 >= 1.0).count(),
                        "room probe grids"
                    );
                }
            }
        }
        // The soft shadows' noise repeats with TAA's jitter (issue #54).
        self.renderer.noise_frame =
            (self.taa.frame_index() % u64::from(self.taa.jitter_phases)) as u32;
        let camera = self.cull_camera(ctx.aspect());
        // The scene's size (the upscaler's input), and the window's, after it (#377).
        let (extent, output) = (self.render_extent, ctx.extent());
        // The day's light changes by orders of magnitude: meter it (the histogram of two frames
        // ago); otherwise the fixed exposure of `--ev100`.
        let metered = self.metered();
        let exposure = if metered {
            let histogram = self.meter.take(frame.slot);
            self.auto_exposure.indoors = !self.exposure_rooms.is_empty()
                && forge_render::region_at(&self.exposure_rooms, self.camera.position).region != 0;
            self.auto_exposure.update(histogram.as_ref(), self.step);
            if self.frame.is_multiple_of(60) {
                tracing::debug!(
                    ev100 = %format_args!("{:.2}", self.auto_exposure.ev100),
                    key = %format_args!("{:.1}", self.auto_exposure.key),
                    daylight = %format_args!("{:.1}", self.auto_exposure.daylight.unwrap_or(0.0)),
                    shade = %format_args!("{:.2}", self.auto_exposure.shade_offset),
                    indoors = self.auto_exposure.indoors,
                    "exposure"
                );
            }
            self.auto_exposure.exposure()
        } else {
            exposure_from_ev100(self.args.ev100)
        };
        // Local exposure (D-067), from the image the display pass shows: built and read this frame.
        let local_middle = self.local_middle();
        let local_settings = self.local_settings;
        // The night's Purkinje shift (D-046) in the display pass.
        let night_on = self.night.is_some() && !self.args.no_purkinje;
        self.display.scotopic = if night_on { 1.0 / exposure } else { 0.0 };
        // Draw jittered into the HDR target, cull with the unjittered camera; DLAA or FSR
        // resolve it with their history, the display pass shows it through the tone curve.
        let taa_frame = self.taa.begin(
            &mut frame.graph,
            self.camera.projection(ctx.aspect()),
            camera.view_proj,
            camera.position,
        );
        if hasher.is_some() {
            // What the motion vectors take from the CPU (#161), bit for bit.
            let bits = |values: &[f32]| {
                values.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, v| {
                    (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3)
                })
            };
            tracing::info!(
                frame = ctx.frames_rendered,
                reprojection = bits(&taa_frame.previous_from_current.to_cols_array()),
                view_proj = bits(&camera.view_proj.to_cols_array()),
                exposure = exposure.to_bits(),
                jitter = ?taa_frame.jitter,
                "taa inputs"
            );
        }
        // The camera in the scene frame, where the probes and the rays live (issue #93).
        let camera_in_scene = camera.position.relative_to(self.scene.origin());
        // The movers where they stand at the sea's time (#79): the barrels' ticks up to it (#177);
        // then the island's walker, or its place under the island while nobody walks (#196).
        if self.args.island.is_some() && self.running.is_none() {
            let mut movers = Vec::new();
            if let Some(barrels) = &mut self.barrels {
                barrels.advance(self.sea_time);
                movers = barrels.transforms();
            }
            movers.extend(
                self.walker
                    .as_ref()
                    .map_or_else(island_walk::Walker::parked, island_walk::Walker::transforms),
            );
            // The sand round the walker after them (#197): its footfalls pressed, its heights
            // sent when they changed, the tiles' ground left to it. It shows the ground, which
            // stands still (a step moves its mover with what it shows), so it has no motion of
            // its own: its pixels move as the camera makes them, and the motion pass skips them.
            let mut still = None;
            if let Some(sand) = &mut self.sand {
                let footfalls = self
                    .walker
                    .as_mut()
                    .map(island_walk::Walker::take_footfalls)
                    .unwrap_or_default();
                sand.follow(
                    self.walker
                        .as_ref()
                        .filter(|_| !self.args.no_sand_window)
                        .map(island_walk::Walker::feet_xz),
                    &footfalls,
                );
                if let Some(field) = sand.field() {
                    self.scene.set_skins(&[Mat4::IDENTITY]);
                    self.scene.set_fields(field);
                }
                self.scene.set_ground_window(sand.rect());
                still = Some(movers.len());
                movers.push(sand.transform());
            }
            self.scene.set_movers_still(&movers, |k| Some(k) == still);
        }
        // The scene's lamps (D-065) at the particles' clock, the nearest that reach the camera, for
        // this frame.
        let time = self.sea_time as f32;
        // The grass's sway at the same clock (#300).
        self.renderer.set_grass_time(time);
        let origin = self.scene.origin();
        let lamps: Vec<_> = self
            .running
            .as_mut()
            .filter(|_| !self.args.no_lamps)
            .map(|r| r.lamps(time))
            .unwrap_or_default()
            .into_iter()
            .map(|l| forge_render::lamps::Lamp {
                position: forge_render::CellPos::from_f64(l.position.as_dvec3())
                    .relative_to(origin),
                ..l
            })
            .collect();
        // Under #338's check, the lamps by their ids in the table: set K out and in again, the
        // others kept up to date, the far lamps made again when a street lamp came or went.
        let lamps = match self.lamp_check.as_mut() {
            Some(check) => {
                let edited = match (check.toggle, ctx.frames_rendered) {
                    (Some(k), 100) => check.remove(k),
                    (Some(k), 150) => check.restore(k),
                    _ => false,
                };
                if edited {
                    tracing::info!(
                        frame = ctx.frames_rendered,
                        "a lamp set removed or added (#338's check)"
                    );
                }
                check.update(&lamps);
                if check.table.take_streets_changed() && !self.args.no_far_lamps {
                    let street: Vec<_> = check
                        .table
                        .lamps()
                        .iter()
                        .filter(|l| l.outside())
                        .copied()
                        .collect();
                    if let Err(e) = self.scene.set_far_lamps(&ctx.device, &street) {
                        tracing::warn!("#338's check: the far lamps: {e}");
                    }
                }
                check.table.lamps().to_vec()
            }
            None => lamps,
        };
        // #338's check of a cell's record (`FORGE_CELL_RECORD=toggle`): the house out at frame
        // 100 and in again at 150, its rooms, panes and lamps as one; the lamps by their ids.
        let lamps = match self.cell_check.as_mut() {
            Some(check) => {
                let mut systems = forge_render::CellSystems {
                    probes: self.probes.as_mut(),
                    glass: self.glass.as_mut(),
                    lamps: &mut check.table,
                };
                let edited = match (check.toggle, ctx.frames_rendered) {
                    (true, 100) => check.record.take().map(|r| {
                        systems.remove(&r);
                        Ok(())
                    }),
                    (true, 150) => Some(
                        systems
                            .add(&ctx.device, &check.sets)
                            .map(|r| check.record = Some(r)),
                    ),
                    _ => None,
                };
                match edited {
                    Some(Ok(())) => tracing::info!(
                        frame = ctx.frames_rendered,
                        "a house's record removed or added (#338's check)"
                    ),
                    Some(Err(e)) => tracing::warn!("#338's check: {e}"),
                    None => {}
                }
                check.update(&lamps);
                if check.table.take_streets_changed() && !self.args.no_far_lamps {
                    let street: Vec<_> = check
                        .table
                        .lamps()
                        .iter()
                        .filter(|l| l.outside())
                        .copied()
                        .collect();
                    if let Err(e) = self.scene.set_far_lamps(&ctx.device, &street) {
                        tracing::warn!("#338's check: the far lamps: {e}");
                    }
                }
                check.table.lamps().to_vec()
            }
            None => lamps,
        };
        // The path reference traces the light a stand-in lamp gives (an open door's glow, D-112):
        // it leaves them out.
        let lamps = if self.renderer.gi_reference != 0 && lamps.iter().any(|l| l.stand_in) {
            lamps.into_iter().filter(|l| !l.stand_in).collect()
        } else {
            lamps
        };
        // ReSTIR DI's street lamps all, however far; the light lists' lamps the nearest.
        let choice = if self.args.all_lamps {
            forge_render::lamps::LampChoice::Every
        } else if self.restir.is_some() && !self.args.lamp_restir {
            forge_render::lamps::LampChoice::Streets
        } else {
            forge_render::lamps::LampChoice::Nearest
        };
        let shares = forge_render::lamps::choose_shares(&lamps, camera_in_scene, choice);
        self.kept_lamps = self
            .scene
            .set_chosen_lamps(frame.slot, &lamps, &shares, camera_in_scene);
        // Each far room's lamps that are on, for their light round its walls (#363).
        if let Some(probes) = self.probes.as_mut() {
            probes.set_room_lamps(&lamps, &shares);
        }
        // The clear panes moved or hidden since the last frame (#325), from the world frame to
        // the scene's.
        if let (Some(glass), Some(running)) = (self.glass.as_mut(), self.running.as_mut()) {
            let o = origin.to_f64();
            for (id, transform) in running.glass_edits(time) {
                let scene = transform.map(|m| {
                    (glam::DMat4::from_translation(-o)
                        * m.as_dmat4()
                        * glam::DMat4::from_translation(o))
                    .as_mat4()
                });
                // By its set under #338's check.
                let id = match &self.glass_check {
                    Some(check) => check
                        .sets
                        .iter()
                        .find(|(_, _, key)| (*key..*key + GLASS_CHECK_PANES).contains(&id))
                        .and_then(|(set, _, key)| glass.pane_of(*set, id - key)),
                    None => Some(id),
                };
                if let Some(id) = id {
                    glass.set_pane(id, scene);
                }
            }
        }
        // #338's check (`FORGE_GLASS_SETS=toggle`): the first pane set out, then in again.
        if let (Some(glass), Some(check)) = (self.glass.as_mut(), self.glass_check.as_mut())
            && let Some(k) = check.toggle
            && let Some((id, set, key)) = check.sets.get_mut(k)
        {
            let edited = match ctx.frames_rendered {
                100 => {
                    glass.remove_panes(*id);
                    Ok(true)
                }
                150 => glass.add_panes(&ctx.device, set, *key).map(|new| {
                    *id = new;
                    true
                }),
                _ => Ok(false),
            };
            match edited {
                Ok(true) => tracing::info!(
                    frame = ctx.frames_rendered,
                    "a pane set removed or added (#338's check)"
                ),
                Ok(false) => {}
                Err(e) => tracing::warn!("#338's check: {e}"),
            }
        }
        // The doorways shut or opened by their doors since the last frame (#327).
        if let (Some(probes), Some(running)) = (self.probes.as_mut(), self.running.as_mut()) {
            for (volume, shut) in running.doorway_edits(time) {
                if let Err(e) = probes.set_doorway(&ctx.device, volume, shut) {
                    tracing::warn!("a doorway's split: {e}");
                }
            }
        }
        // #338's check (`FORGE_REGION_SETS=toggle`): the first region set out, then in again.
        if let (Some(probes), Some((id, volumes))) =
            (self.probes.as_mut(), self.region_check.as_mut())
        {
            let edited = match ctx.frames_rendered {
                100 => probes.remove_regions(*id).map(|()| true),
                150 => probes.add_regions(&ctx.device, volumes).map(|new| {
                    *id = new;
                    true
                }),
                _ => Ok(false),
            };
            match edited {
                Ok(true) => tracing::info!(
                    frame = ctx.frames_rendered,
                    "a region set removed or added (#338's check)"
                ),
                Ok(false) => {}
                Err(e) => tracing::warn!("#338's check: {e}"),
            }
        }
        // The clear glass's rooms glow with what the frame leaves unlit of their lamps (#284).
        if let Some(glass) = &self.glass {
            glass.set_unlit(
                frame.slot,
                &forge_render::lamps::unlit(lamps.len(), &shares),
            );
        }
        // The scene's movers (#216): the lab's bodies between their last two ticks (#136).
        if let Some(running) = &mut self.running {
            running.movers(&mut self.scene);
        }
        // Its cells streamed round the camera (D-096): the camera (the scene frame) to the
        // streamer's worker, its edits into the scene (`Running::cells`). The cells' sets go to an
        // empty table: their rooms, panes and lamps are not taken yet.
        if let Some(streamer) = self.running.as_mut().and_then(|r| r.cells()) {
            let at = self.camera.position.as_dvec3();
            let seq = streamer.view_facing(at, Some(self.camera.forward().as_dvec3()));
            let mut table = forge_render::lamps::LampTable::new(0);
            let mut systems = forge_render::CellSystems {
                probes: None,
                glass: None,
                lamps: &mut table,
            };
            let started = std::time::Instant::now();
            // A scripted run (frames counted, a capture) waits for the worker: its picture must
            // not hang on the worker's timing. A played one never waits: it takes an edit a frame
            // as they come. Waiting, a flight over an authored city stalled 35 to 67 ms whenever
            // an edit brought thousands of pieces (the owner, 2026-11-11), and every frame paid
            // the worker's test of the pieces in reach. Its first frames wait all the same: the
            // world it opens on is whole. `FORGE_CELLS_REALTIME=1` or `0` says which, whatever
            // the run.
            let realtime = match std::env::var("FORGE_CELLS_REALTIME").ok().as_deref() {
                Some("0") => false,
                Some(_) => true,
                None => {
                    self.frame > 2
                        && self.args.frames.is_none()
                        && self.args.capture.is_none()
                        && self.args.capture_every.is_none()
                }
            };
            let took = if realtime {
                streamer.update(&ctx.device, &mut self.scene, &mut systems, 1, None)
            } else {
                streamer.update_settled(seq, &ctx.device, &mut self.scene, &mut systems)
            };
            match took {
                Ok(took) if took.edits > 0 => tracing::debug!(
                    frame = ctx.frames_rendered,
                    loaded = took.loaded,
                    unloaded = took.unloaded,
                    worker_ms = took.worker_s * 1e3,
                    frame_ms = started.elapsed().as_secs_f64() * 1e3,
                    "cells streamed (D-096)"
                ),
                Ok(_) => {}
                Err(e) => tracing::warn!("the cells' streaming: {e}"),
            }
        }
        // The glass tank's liquid (#156): the statistics a frame in this slot asked for, then the
        // substeps the lab's ticks owe it, on the async compute queue.
        // Its buffer imported once, for the simulation and the drawing both.
        let liquid_state = self.liquid.as_ref().map(|l| l.import(&mut frame.graph));
        if let (Some(liquid), Some(state), Some(running)) =
            (&self.liquid, liquid_state, self.running.as_mut())
        {
            if let Some(stats) = liquid.take_stats(frame.slot)
                && let Some(tick) = self.liquid_asked[frame.slot.index].take()
            {
                log_liquid(tick, &stats, liquid.tank());
            }
            let (mut steps, now) = running.liquid_steps();
            if std::mem::take(&mut self.liquid_reset) {
                liquid.reset();
                steps.clear();
            }
            let every = self.liquid_log.max(1);
            let ask = now >= self.liquid_next_log;
            if ask {
                self.liquid_next_log = (now / every + 1) * every;
            }
            self.liquid_asked[frame.slot.index] = ask.then_some(now);
            liquid.simulate(&mut frame.graph, state, frame.slot, &steps, ask);
        }
        // The shadow rings are denoised as the rays are, where a denoiser is on (D-108).
        self.renderer.ring_denoised = self.renderer.shadow_rings
            && self.sun_shadow_on.is_some()
            && self.flags.has(CullFlags::SHADOWS)
            && self.renderer.sun_angular_radius > 0.0;
        let targets = self.renderer.draw(
            &mut frame.graph,
            frame.slot,
            DrawParams {
                scene: &self.scene,
                view_proj: taa_frame.jittered_projection * self.camera.view_rotation(),
                cull: camera,
                // The LOD error is meant in output pixels (as the asteroids'): drawn smaller, the
                // geometry stays as detailed as on screen (#377).
                lod_threshold_px: self.args.lod_error
                    * (extent.height as f32 / output.height.max(1) as f32),
                draw_jitter: taa_frame.jitter
                    / glam::Vec2::new(extent.width as f32, extent.height as f32),
                flags: self.flags,
                extent,
                wireframe: self.wireframe,
                exposure,
                sw_raster: self.args.sw_raster,
                instance_occlusion: self.args.instance_occlusion,
                instance_cells: !self.args.no_instance_cells,
                sw_raster_area: self.args.sw_raster_area,
            },
        )?;
        // The ground of the city is the surface of an Earth-sized planet: the camera in its
        // frame, in km (`--origin` moves the scene, not the planet). The sky fills what the
        // resolve leaves and hazes the rest (issue #43).
        let view_km = Vec3::new(
            self.camera.position.x * 1e-3,
            self.atmosphere.params.bottom_radius + self.camera.position.y.max(1.0) * 1e-3,
            self.camera.position.z * 1e-3,
        );
        let air =
            self.atmosphere
                .frame(&mut frame.graph, frame.slot, view_km, self.renderer.sun_dir);
        // The sky's tables first: the resolve lights the shaded sides with its irradiance
        // (issue #47). The cloud layer's images, this frame's and last (#145).
        let cloud_images = self.clouds.as_ref().map(|c| c.images(&mut frame.graph));
        let sky_view_proj = taa_frame.jittered_projection * self.camera.view_rotation();
        // The night's sky (D-046): the Moon, the second light, the airglow and the stars, a
        // star about a pixel wide.
        let pixel_angle = 2.0 * (0.5 * self.camera.fov_y).tan() / extent.height.max(1) as f32;
        let night = self
            .night
            .as_ref()
            .zip(self.night_now)
            .map(|(night, (at, lights))| night.sky(&at, &lights, pixel_angle, self.night_settings));
        let sky = self.sky.tables(
            &mut frame.graph,
            frame.slot,
            &air,
            SkyParams {
                view_proj: sky_view_proj,
                camera: Vec3::ZERO,
                sun_dir: self.renderer.sun_dir,
                sun_angular_radius: forge_render::starfield::SUN_ANGULAR_RADIUS_1AU,
                luminance_scale: self.renderer.sun_illuminance * exposure,
                light_share: self.sky_light_share,
                light_white: self.sky_light_white,
                aerial_far_km: 8.0,
                march_beyond: false,
                haze: 1.0,
                night,
                environment: self
                    .environment
                    .as_ref()
                    .map(|(map, scale)| (map.sampled(), *scale)),
            },
            targets.depth,
            taa_frame.color,
            cloud_images.map(|(this, _)| this),
            extent,
        );
        // The clouds marched after the tables (their sun through the air, the sky's light),
        // before the compose lays them over the sky; the weather drifting on a 10 m/s wind.
        // Their shadow on the sun's light for the resolve.
        let mut cloud_shadow = None;
        // The sky's light for the resolve, its reflections and the probes: with the clouds in it
        // when there are clouds (#163). The clouds themselves and the water keep the clear sky's
        // (the water's reflections take the clouds from the screen), and so do the rays the
        // water traces.
        let mut scene_light = sky.light;
        if let (Some(clouds), Some(images)) = (&self.clouds, cloud_images) {
            let time = self.sea_time as f32;
            let params = CloudParams {
                camera: [self.camera.position.x, self.camera.position.z],
                drift: [8.0 * time, 6.0 * time],
                previous: self.clouds_previous,
                ..CloudParams::fair(self.args.clouds)
            };
            clouds.march(&mut frame.graph, frame.slot, &sky, params, images);
            cloud_shadow = Some(clouds.shadow(&mut frame.graph, frame.slot, &sky, params));
            if !self.args.no_cloud_light {
                let table = clouds.sky_table(&mut frame.graph, frame.slot, &sky);
                scene_light = self.sky.light_with(&mut frame.graph, &sky, table);
            }
            self.clouds_previous = sky_view_proj;
        }
        // The sea's waves (issue #105), on the async compute queue; the surface drawn from
        // them after the sky's compose.
        let waves = if let Some((water, _, _)) = &self.water {
            let time = self.sea_time as f32;
            self.sea_time_submitted = time;
            Some(water.update(&mut frame.graph, time))
        } else {
            None
        };
        // The sand the swash ran up is wet (#105) and the floor under the sea takes the waves'
        // caustics (#108): the resolve's layered ground reads the shore and the waves.
        let wet_ground = self.water.as_ref().and_then(|(cascades, surface, _)| {
            let caustics = waves
                .as_ref()
                .filter(|_| !self.args.no_caustics)
                .map(|waves| WaterCaustics {
                    cascades,
                    waves,
                    sun_dir: self.renderer.sun_dir,
                });
            surface.wet_ground(
                &mut frame.graph,
                frame.slot,
                self.sea_time_submitted,
                caustics,
            )
        });
        // The probes' light in place of the open sky's (issue #53): after the sky's tables,
        // which light their rays' misses, before the resolve.
        let probe_extent = self.probes.as_ref().map(|p| p.irradiance_extent());
        let probe_distance_extent = self.probes.as_ref().map(|p| p.distance_extent());
        let probes = match &mut self.probes {
            Some(probes) if self.probes_on && self.sky_light && !in_space => {
                if !self.probes_live {
                    probes.reset();
                }
                self.probes_live = true;
                // The rotations repeat with the jitter, once per round of turns (issue #103).
                let cycle = u64::from(self.taa.jitter_phases) * u64::from(probes.params().cadence);
                let drift = self.args.probe_drift.as_ref().map_or(Vec3::ZERO, |v| {
                    let z = v.get(1).copied().unwrap_or(0.0);
                    let t = self.frame as f32 * self.step;
                    Vec3::new(v[0], 0.0, z) * v.get(2).map_or(t, |&stop| t.min(stop))
                });
                // D-088: the finest cascade ahead along the view, as far as it reaches. In a room
                // a fixed 20 m left the camera outside it (against Forge's path 0.230 → 0.272);
                // down the Bistro's street it gained (0.059 → 0.041). The distance moves in steps,
                // so a still camera's cascade never flips across a cell's edge.
                let reach = self.view_reach.read(frame.slot).unwrap_or(0.0);
                let focus = reach.min(self.probe_ahead);
                if (focus - self.probe_focus).abs() > PROBE_FOCUS_STEP || self.probe_ahead <= 0.0 {
                    self.probe_focus = focus;
                }
                probes.set_focus(self.camera.forward() * self.probe_focus);
                probes.set_debug(&ctx.device, self.probe_debug)?;
                // The far rooms' daylight follows the sun (#356).
                probes.set_sun(
                    self.renderer.sun_dir,
                    self.renderer.sun_color,
                    self.renderer.sun_illuminance,
                );
                Some(probes.update(
                    &mut frame.graph,
                    frame.slot,
                    self.renderer.frame_address(frame.slot),
                    scene_light,
                    camera_in_scene + drift,
                    self.taa.frame_index() % cycle,
                    targets.movers,
                    cloud_shadow,
                ))
            }
            _ => {
                self.probes_live = false;
                None
            }
        };
        // The sun's soft shadow denoised by NVIDIA's SIGMA (#172) or AMD's FidelityFX (#173),
        // D-049: a ray a pixel before the resolve, which then reads the result in place of its
        // own ray.
        let denoising = self.sun_shadow_on.filter(|_| {
            self.flags.has(CullFlags::SHADOWS)
                && self.renderer.sun_angular_radius > 0.0
                && (self.scene.rays().is_some() || self.renderer.shadow_rings)
        });
        // Whether D-088's bounce lights the frame (below): its rays, REBLUR, and the guides the
        // sun's shadow rays write for it.
        let bounce_planned = self.renderer.gi_trace
            && self.sky_light
            && !in_space
            && self.diffuse_denoiser.is_some()
            && denoising.is_some();
        // The sky's light (in space, its constant fill), occluded by what the depth shows around
        // each pixel (issue #48); under D-088's bounce only the contacts its denoiser blurs.
        let occlusion = ((self.sky_light || in_space) && self.ao_on).then(|| {
            // The pixels of thin occluders, which it leaves out (D-117).
            let thin_mask = self
                .ao_thin_materials
                .then(|| {
                    self.renderer
                        .thin_mask(&mut frame.graph, frame.slot, &self.scene, &targets)
                })
                .flatten();
            self.gtao.draw(
                &mut frame.graph,
                targets.depth,
                extent,
                GtaoParams {
                    projection: taa_frame.jittered_projection,
                    frame: self.taa.frame_index() % u64::from(self.taa.jitter_phases),
                    radius: if bounce_planned {
                        self.ao_contact
                    } else {
                        self.args.ao_radius
                    },
                    ignore_nearer: self.ao_ignore_nearer,
                    // Where the occlusion reaches `r.ao.radius`; the bounce's contacts are
                    // short of what stands free before a wall, and keep their match.
                    thin_occluders: if bounce_planned { 0.0 } else { self.ao_thin },
                    thin_mask,
                },
            )
        });
        if let Some(h) = hasher {
            use forge_render::debug_hash::HashKind;
            if let (Some(light), Some([w, hgt])) = (probes.as_ref(), probe_extent) {
                let atlas = forge_gpu::vk::Extent2D {
                    width: w,
                    height: hgt,
                };
                h.add(
                    &mut frame.graph,
                    light.irradiance(),
                    HashKind::Float4,
                    atlas,
                );
                if std::env::var_os("FORGE_HASH_PROBES").is_some() {
                    h.add_tiles(&mut frame.graph, light.irradiance(), atlas);
                }
            }
            if let Some(ao) = occlusion {
                h.add(&mut frame.graph, ao, HashKind::Float4, extent);
            }
        }
        // The mirror rays' history (#176, D-050): the glass's reflections settled before TAA.
        let steadied = !self.args.no_reflection_history
            && self.sky_light
            && !in_space
            && self.flags.has(CullFlags::SKY_REFLECTIONS)
            && self.flags.has(CullFlags::RAY_REFLECTIONS)
            && (self.scene.rays().is_some() || self.renderer.reflections_on_screen);
        // The motion vectors before the resolve when the denoiser reprojects through them or the
        // reflections pass moves them towards its reflections (`r.reflections.motion`, which did
        // nothing without a denoiser until the review of 2026-10-28), else after it (they are
        // reused below): the camera's, the movers' own (#79) and the grass blades' in the wind
        // (#300).
        let mut early_motion = None;
        if denoising.is_some() || (steadied && self.reflection_motion) {
            let motion = self
                .taa
                .motion_vectors(&mut frame.graph, &taa_frame, targets.depth);
            if !self.args.no_mover_motion {
                self.renderer.mover_motion(
                    &mut frame.graph,
                    frame.slot,
                    &self.scene,
                    &targets,
                    motion,
                    camera.view_proj,
                    taa_frame.previous_from_current,
                    taa_frame.jitter,
                );
            }
            self.renderer.grass_motion(
                &mut frame.graph,
                frame.slot,
                &targets,
                motion,
                camera.view_proj,
                taa_frame.previous_from_current,
                taa_frame.jitter,
            );
            early_motion = Some(motion);
        }
        let mut sun_shadow = None;
        // The shadow rays' guides, TAA's motion and NRD's camera, for the diffuse bounce's
        // denoiser (D-088).
        let mut nrd_guides = None;
        if let Some(index) = denoising {
            let denoiser = &mut self.sun_shadows[index];
            if taa_frame.reset {
                denoiser.reset_history();
            }
            let shadow_camera = forge_render::SunShadowCamera {
                view: self.camera.view_rotation(),
                projection: self.camera.projection(ctx.aspect()),
                position: camera.position,
                jitter: taa_frame.jitter,
            };
            let shadow_frame = denoiser.frame(
                shadow_camera,
                self.renderer.sun_dir,
                self.renderer.noise_frame,
                self.step * 1000.0,
            );
            let closest = denoiser.needs_closest_hit();
            if let Some(rays) = self.renderer.trace_sun_shadow(
                &mut frame.graph,
                frame.slot,
                targets,
                extent,
                forge_render::SunShadowDenoiser::view_z_row(&shadow_camera),
                self.renderer.sun_angular_radius.tan(),
                closest,
            ) && let Some(motion) = early_motion
            {
                nrd_guides = Some((
                    rays,
                    motion,
                    shadow_frame.camera(),
                    forge_render::SunShadowDenoiser::view_z_row(&shadow_camera),
                ));
                let denoiser: &'f forge_render::SunShadowDenoiser = &self.sun_shadows[index];
                sun_shadow = Some(denoiser.denoise(
                    &mut frame.graph,
                    frame.slot,
                    rays,
                    motion,
                    &shadow_frame,
                )?);
                // The shadow rays' three images and the denoised shadow (#204: a frame that lays
                // the transients out again lost them in the serial frame).
                if let (Some(h), Some(out)) = (hasher, sun_shadow) {
                    use forge_render::debug_hash::HashKind;
                    h.add(&mut frame.graph, rays.penumbra, HashKind::Float4, extent);
                    h.add(&mut frame.graph, rays.view_z, HashKind::Float4, extent);
                    h.add(
                        &mut frame.graph,
                        rays.normal_roughness,
                        HashKind::Float4,
                        extent,
                    );
                    h.add(&mut frame.graph, out, HashKind::Float4, extent);
                }
            }
        }
        // The shadow rings (D-108) take the denoiser's place in the resolve; with rays the shadow
        // rays still run for the bounce's guides, so that one term changes and the others don't.
        if let Some(rings) = targets.sun_rings {
            sun_shadow = Some(rings);
        }
        let mut reflection_history = None;
        if steadied {
            if taa_frame.reset {
                self.reflection_history.reset_history();
            }
            self.reflection_history.advance();
            let history: &'f forge_render::ReflectionHistory = &self.reflection_history;
            reflection_history = Some(forge_render::ReflectionHistoryFrame {
                motion: early_motion.filter(|_| self.reflection_motion),
                ..history.frame(
                    &mut frame.graph,
                    frame.slot,
                    taa_frame.previous_from_current,
                    taa_frame.jitter,
                    // Reversed-Z, infinite: clip z is the near plane.
                    self.camera.projection(ctx.aspect()).w_axis.z,
                    self.scene.movers(),
                )
            });
        } else {
            self.reflection_history.reset_history();
        }
        // The lamps' light before the resolve (D-065): ReSTIR DI's of the street lamps (or with
        // `--lamp-restir` of every lamp, or of those past the nearest with `--lamp-restir-near`),
        // and for the rest their shadow rays and the share of their light that reaches each
        // pixel, filtered over its neighbours; without (`--no-lamp-filter`), the resolve's own
        // rays.
        let restir_all = self.args.lamp_restir && self.args.lamp_restir_near.is_none();
        let split = self.args.lamp_restir && self.args.lamp_restir_near.is_some();
        if let Some(restir) = self.restir.as_mut() {
            restir.prepare(
                frame.slot,
                &self.kept_lamps,
                forge_render::RestirParams {
                    clip_from_relative: self.camera.projection(ctx.aspect())
                        * self.camera.view_rotation(),
                    previous_from_current: taa_frame.previous_from_current,
                    reset: taa_frame.reset,
                    outside_only: !self.args.lamp_restir,
                    first_lamp: self.args.lamp_restir_near.unwrap_or(0),
                    extent,
                },
            );
        }
        let restir = self.restir.as_ref().and_then(|restir| {
            let restir: &'f forge_render::LampRestir = restir;
            restir.draw(
                &mut frame.graph,
                frame.slot,
                &self.renderer,
                &self.scene,
                targets,
                extent,
                probes,
            )
        });
        // Every lamp's light denoised by its own REBLUR (#372), on its guide and the sun's shadow
        // rays' view depth as the bounce's; its history starts over after a frame it did not
        // denoise.
        let denoised = match (restir, nrd_guides) {
            (Some(restir), Some((rays, motion, camera, _))) if restir_all || split => {
                if !self.lamp_denoiser_tried {
                    self.lamp_denoiser_tried = true;
                    match forge_render::LampDenoiser::reblur(&ctx.device, &nrd_dir(), extent) {
                        Ok(denoiser) => self.lamp_denoiser = Some(denoiser),
                        Err(error) => {
                            tracing::info!(%error, "no NRD: each pixel's ReSTIR sample lights it")
                        }
                    }
                }
                match self.lamp_denoiser.as_mut() {
                    Some(denoiser) => {
                        if !self.lamp_denoised {
                            denoiser.reset_history();
                        }
                        let reblur_frame = denoiser.frame(camera);
                        let denoiser: &'f forge_render::LampDenoiser = denoiser;
                        Some(denoiser.denoise(
                            &mut frame.graph,
                            frame.slot,
                            restir,
                            rays.view_z,
                            motion,
                            &reblur_frame,
                        )?)
                    }
                    None => None,
                }
            }
            _ => None,
        };
        self.lamp_denoised = denoised.is_some();
        // Past the nearest lamps, their light packed beside the lists' share: denoised, or each
        // pixel's sample without NRD.
        let (restir_diffuse, restir) = match (self.restir.as_ref(), restir) {
            (Some(pass), Some(light)) if split => {
                let pass: &'f forge_render::LampRestir = pass;
                let (diffuse, specular) = denoised.unwrap_or((light.diffuse, light.specular));
                (
                    None,
                    Some(pass.pack(&mut frame.graph, diffuse, specular, extent)),
                )
            }
            _ => (
                denoised.map(|(diffuse, _)| diffuse),
                denoised
                    .map(|(_, specular)| specular)
                    .or(restir.map(|r| r.light)),
            ),
        };
        let share = if (restir_all && restir.is_some()) || self.args.no_lamp_filter {
            None
        } else {
            self.renderer.lamp_shadows(
                &mut frame.graph,
                frame.slot,
                &self.scene,
                targets,
                extent,
                probes,
                restir.is_some(),
            )
        };
        let lamp_shadows = LampShadows {
            share,
            restir,
            restir_all: restir_all && restir.is_some(),
            restir_diffuse,
        };
        if let Some(h) = hasher {
            for image in lamp_shadows.images() {
                h.add(
                    &mut frame.graph,
                    image,
                    forge_render::debug_hash::HashKind::Float4,
                    extent,
                );
            }
        }
        // How far the view reaches, for the probes' finest cascade a few frames on (D-088).
        if self.probe_ahead > 0.0 && probes.is_some() {
            let reach: &'f forge_render::ViewReach = &self.view_reach;
            reach.measure(
                &mut frame.graph,
                frame.slot,
                targets.depth,
                extent,
                camera.near,
            );
        }
        // D-088's diffuse bounce, traced before the resolve (`r.gi.trace`), denoised by REBLUR:
        // where NRD or the sun's shadow rays' guides are missing, the probes light alone.
        let mut diffuse_bounce = None;
        let mut denoised = false;
        self.cache_was_on = false;
        self.sharc_was_on = false;
        self.nrc_was_on = false;
        if self.renderer.gi_trace && self.sky_light && !in_space && self.scene.rays().is_some() {
            let reblur = self.diffuse_denoiser.as_mut().zip(nrd_guides);
            let reblur_frame = reblur.map(|(d, (.., camera, _))| d.frame(camera));
            let for_denoiser = nrd_guides
                .filter(|_| reblur_frame.is_some())
                .map(|(.., view_z)| forge_render::DiffuseForDenoiser {
                    view_z,
                    hit_distance: forge_render::diffuse_bounce::HIT_DISTANCE,
                });
            // D-088's surface cache: the light where the bounce's rays meet a surface.
            let cache = match &mut self.surface_cache {
                Some(cache)
                    if self.cache_mode == forge_render::settings::GI_CACHE_PORT
                        && for_denoiser.is_some() =>
                {
                    Some(cache.update(
                        &mut frame.graph,
                        frame.slot,
                        self.renderer.frame_address(frame.slot),
                        scene_light,
                        probes,
                        camera_in_scene,
                        targets.movers,
                    ))
                }
                _ => None,
            };
            self.cache_was_on = cache.is_some();
            // Or NVIDIA's SHaRC in its place.
            let sharc = match &mut self.sharc {
                Some(sharc) if sharc_wanted && for_denoiser.is_some() => Some(sharc.update(
                    &mut frame.graph,
                    frame.slot,
                    self.renderer.frame_address(frame.slot),
                    targets,
                    extent,
                    scene_light,
                    probes,
                    camera_in_scene,
                )),
                _ => None,
            };
            self.sharc_was_on = sharc.is_some();
            // Or NVIDIA's NRC (D-088's trial).
            let nrc = match &mut self.nrc {
                Some(nrc)
                    if self.cache_mode == forge_render::settings::GI_CACHE_NRC
                        && for_denoiser.is_some() =>
                {
                    match nrc.update(
                        &mut frame.graph,
                        frame.slot,
                        self.renderer.frame_address(frame.slot),
                        targets,
                        extent,
                        scene_light,
                        probes,
                        camera_in_scene,
                        exposure,
                        self.renderer.sun_illuminance,
                    ) {
                        Ok(light) => Some(light),
                        Err(error) => {
                            tracing::warn!(%error, "NRC failed: the probes' light at the hits");
                            self.nrc_failed = true;
                            None
                        }
                    }
                }
                _ => None,
            };
            self.nrc_was_on = nrc.is_some();
            let traced = for_denoiser.and_then(|for_denoiser| {
                self.renderer.trace_diffuse(
                    &mut frame.graph,
                    frame.slot,
                    targets,
                    extent,
                    scene_light,
                    probes,
                    cache,
                    sharc,
                    nrc,
                    Some(for_denoiser),
                )
            });
            if let (Some(nrc), Some(bounce)) = (nrc, traced) {
                nrc.train_and_resolve(&mut frame.graph, bounce, extent);
            }
            diffuse_bounce = match (
                traced,
                self.diffuse_denoiser.as_ref(),
                nrd_guides,
                reblur_frame,
            ) {
                (Some(bounce), Some(denoiser), Some((rays, motion, ..)), Some(reblur_frame)) => {
                    denoised = true;
                    let denoiser: &'f forge_render::DiffuseDenoiser = denoiser;
                    Some(denoiser.denoise(
                        &mut frame.graph,
                        frame.slot,
                        bounce,
                        rays,
                        motion,
                        &reblur_frame,
                    )?)
                }
                _ => None,
            };
        }
        // REBLUR's history starts over after a frame it did not denoise.
        self.diffuse_was_on = denoised;
        let ambient = AmbientLight {
            sky: (self.sky_light && !in_space).then_some(scene_light),
            occlusion,
            probes,
            wet_ground,
            movers: targets.movers,
            clouds: cloud_shadow,
            sun_shadow,
            diffuse_bounce,
            reflection_history,
            lamp_shadows,
        };
        // The near light (D-108): its history turns once a frame, then its passes. Off for a frame
        // or more, what its images hold is of another view.
        if self.renderer.screen_gi_on
            && let Some(gi) = self.screen_gi.as_mut()
        {
            if !self.screen_gi_drawn {
                gi.invalidate();
            }
            gi.advance();
        }
        self.screen_gi_drawn = self.renderer.screen_gi_on && self.screen_gi.is_some();
        let near_light = self
            .screen_gi
            .as_ref()
            .filter(|_| self.renderer.screen_gi_on)
            .map(|gi| {
                gi.draw(
                    &mut frame.graph,
                    targets.depth,
                    forge_render::screen_gi::ScreenGiView {
                        projection: taa_frame.jittered_projection,
                        previous_from_current: taa_frame.previous_from_current,
                        frame: (self.taa.frame_index() % 64) as u32,
                        reset: taa_frame.reset,
                    },
                    self.screen_gi_settings,
                )
            });
        let ambient = AmbientLight {
            diffuse_bounce: ambient.diffuse_bounce.or(near_light.map(|n| n.near)),
            ..ambient
        };
        // The light the heights seen from above leave each surface (D-108 step 6), which the
        // resolve reads in the open sky's place; nothing where it is off or under probes.
        let height_view = forge_render::height_light::HeightLightView {
            view_proj: taa_frame.jittered_projection * self.camera.view_rotation(),
            previous_from_current: taa_frame.previous_from_current,
            frame: (self.taa.frame_index() % 64) as u32,
            reset: taa_frame.reset,
            camera: camera_in_scene,
            lamps: Some(self.scene.height_lamps(frame.slot)),
        };
        self.renderer.gather_height_light(
            &mut frame.graph,
            frame.slot,
            targets,
            &ambient,
            height_view,
        );
        // And each pane of the glass (#465): its cloths take it as the wall round them does.
        let pane_light = self
            .glass
            .as_ref()
            .and_then(|glass| glass.pane_light(frame.slot))
            .and_then(|panes| {
                self.renderer.gather_pane_light(
                    &mut frame.graph,
                    frame.slot,
                    targets,
                    &ambient,
                    height_view,
                    panes,
                )
            });
        self.renderer.capture_reflection_cubes(
            &mut frame.graph,
            frame.slot,
            &self.scene,
            targets,
            &ambient,
        );
        self.renderer.resolve(
            &mut frame.graph,
            frame.slot,
            targets,
            taa_frame.color,
            extent,
            None,
            ambient,
        );
        if let (Some(gi), Some(near)) = (self.screen_gi.as_ref(), near_light) {
            gi.keep_light(
                &mut frame.graph,
                near.light,
                taa_frame.color,
                targets.depth,
                self.renderer.sun_illuminance * exposure / std::f32::consts::PI,
            );
        }
        // The scene colour as the resolve left it, before the sky's compose (#277).
        if let Some(h) = hasher {
            use forge_render::debug_hash::HashKind;
            h.add(&mut frame.graph, taa_frame.color, HashKind::Float4, extent);
        }
        // The far plants' impostors where their meshes fade (D-075 step 4): over the resolve's
        // colour and the scene's depth, before the sky hazes them with the rest.
        if let Some(impostors) = &self.impostors {
            impostors.draw(
                &mut frame.graph,
                frame.slot,
                &forge_render::impostor::ImpostorView {
                    view_proj: taa_frame.jittered_projection * self.camera.view_rotation(),
                    previous_from_current: taa_frame.previous_from_current,
                    jitter: taa_frame.jitter,
                    camera: camera.position,
                    p11: camera.p11,
                    near: camera.near,
                    texture_lod_bias: self.renderer.texture_lod_bias,
                    noise_frame: self.renderer.noise_frame,
                    sun_dir: self.renderer.sun_dir,
                    sun_color: self.renderer.sun_color,
                    sun_illuminance: self.renderer.sun_illuminance,
                    exposure,
                    sky: (self.sky_light && !in_space).then_some(scene_light),
                    clouds: cloud_shadow,
                    camera_in_scene,
                    tlas: self.scene.rays().map_or(0, |r| r.tlas_address()),
                    static_tlas: targets.movers.and_then(|m| m.static_tlas),
                    movers_tlas: self.scene.rays().and_then(|r| {
                        let address = r.movers_address();
                        let storage = targets.movers.and_then(|m| m.tlas)?;
                        (address != 0).then_some((address, storage))
                    }),
                    probes,
                    sun_rings: targets.rings.map(|r| r.sun()),
                    crowns: self
                        .scene
                        .rays()
                        .map(|r| (r.crowns_tlas_address(), r.crowns_address())),
                    extent,
                },
                taa_frame.color,
                targets.depth,
                early_motion,
            );
        }
        if let Some(space) = self.space.as_mut() {
            // Space's sky where nothing was drawn: the stars, the sun's disc, the planet and its
            // air seen from orbit; no haze over the ship.
            let planet = space.planet.frame(
                &mut frame.graph,
                frame.slot,
                space.view,
                self.renderer.sun_dir,
            );
            space.starfield.draw(
                &mut frame.graph,
                taa_frame.color,
                targets.depth,
                extent,
                sky_view_proj,
                self.renderer.sun_dir,
                exposure,
                Some(planet),
            );
        } else if card.is_none() {
            self.sky.compose(
                &mut frame.graph,
                &sky,
                targets.depth,
                taa_frame.color,
                extent,
            );
        }
        if let Some(h) = hasher {
            use forge_render::debug_hash::HashKind;
            if let Some((clouds, _)) = cloud_images {
                h.add(&mut frame.graph, clouds, HashKind::Float4, extent);
            }
            h.add(&mut frame.graph, taa_frame.color, HashKind::Float4, extent);
            h.add(&mut frame.graph, targets.depth, HashKind::Depth, extent);
            h.add(&mut frame.graph, targets.visibility, HashKind::Uint, extent);
            if let (Some(light), Some([w, hgt])) = (probes.as_ref(), probe_distance_extent) {
                let atlas = forge_gpu::vk::Extent2D {
                    width: w,
                    height: hgt,
                };
                h.add(&mut frame.graph, light.distance(), HashKind::Float4, atlas);
            }
        }
        // The splashes' reactive mask for TAA (#107), when spray is alive.
        let mut reactive = None;
        if let (Some((cascades, surface, _)), Some(waves)) = (&self.water, &waves) {
            // The barrels nearest the camera part the rivers' flow, and make waves in still
            // water (#107).
            let camera = Vec2::new(camera_in_scene.x, camera_in_scene.z);
            if let Some(barrels) = self.barrels.as_ref().filter(|_| !self.args.no_floaters) {
                surface.set_floaters(&barrels.floaters(camera));
            }
            // The flood's water as the lab's world holds it (#144): through the GPU's finer layer
            // that shadows its columns (#162), or the columns themselves.
            let columns = if self.args.no_gpu_water {
                None
            } else {
                self.running.as_mut().and_then(|r| r.columns())
            };
            if let Some((now, pool)) = columns {
                if self.shallow.is_none() {
                    let grid = forge_render::ShallowGrid {
                        columns: [pool.size[0] as u32, pool.size[1] as u32],
                        spacing: pool.spacing,
                        origin: [pool.origin[0] as f32, pool.origin[1] as f32],
                        ratio: self.args.gpu_water_ratio.max(1),
                    };
                    let mut layer =
                        forge_render::ShallowLayer::new(&ctx.device, &ctx.shaders, grid)?;
                    layer.params = forge_render::ShallowParams {
                        substeps: self.args.gpu_water_substeps.max(1),
                        rate: self.args.gpu_water_rate.clamp(0.0, 1.0),
                        friction: pool.friction,
                        gravity: pool.gravity,
                    };
                    tracing::info!(
                        cells = ?grid.cells(),
                        cell_m = grid.fine_spacing(),
                        mib = format!("{:.1}", layer.bytes() as f64 / 1_048_576.0),
                        "the GPU's water layer"
                    );
                    self.shallow = Some(layer);
                }
                let layer = self.shallow.as_ref().expect("made above");
                // The ticks the columns took since the last frame; anything else (a reset, a
                // replay, a correction from the server) starts the layer again from them.
                let ticks = match self.shallow_tick {
                    Some(last) if now >= last && now - last <= 8 => (now - last) as u32,
                    _ => {
                        layer.reset();
                        0
                    }
                };
                self.shallow_tick = Some(now);
                if let Some(stats) = layer.take_stats(frame.slot) {
                    tracing::info!(
                        tick = now,
                        volume_m3 = format!("{:.3}", stats.volume),
                        columns_m3 = format!("{:.3}", stats.columns),
                        gap = format!(
                            "{:.3}%",
                            100.0 * (stats.volume - stats.columns) / stats.columns.max(1e-9)
                        ),
                        mean_gap_mm = format!("{:.2}", 1000.0 * stats.mean_gap),
                        largest_gap_mm = format!("{:.1}", 1000.0 * stats.largest_gap),
                        "the GPU's water layer"
                    );
                }
                let (u, w) = pool.faces();
                let state = layer.import(&mut frame.graph);
                layer.simulate(
                    &mut frame.graph,
                    state,
                    frame.slot,
                    forge_render::ShallowColumns {
                        depth: &pool.depth,
                        u,
                        w,
                        floats: &pool.displaced,
                        bed: &pool.bed,
                    },
                    ticks,
                    forge_sim::TICK,
                    ctx.frames_rendered.is_multiple_of(60),
                );
                let grid = layer.grid();
                surface.set_pool_on_gpu(forge_render::WaterPoolOnGpu {
                    buffer: state.buffer,
                    samples: state.samples,
                    origin: grid.fine_origin(),
                    spacing: grid.fine_spacing(),
                    size: grid.cells(),
                });
            } else if let Some(pool) = self.running.as_mut().and_then(|r| r.pool()) {
                surface.set_pool(&WaterPool {
                    origin: pool.origin,
                    spacing: pool.spacing,
                    size: pool.size,
                    samples: &pool.samples,
                });
            }
            // The foam the splashes left where their drops landed (#107's polish), faded, for the
            // water to whiten by and the wakes to ring from; this frame's landings add to it
            // after.
            let splash_foam = self
                .splashes
                .as_ref()
                .map(|s| s.foam(&mut frame.graph, camera_in_scene, self.sea_time_submitted));
            let wakes = self
                .wakes
                .as_ref()
                .zip(self.barrels.as_ref())
                .map(|(wakes, barrels)| {
                    wakes.update(
                        &mut frame.graph,
                        frame.slot,
                        &barrels.wakes(camera),
                        splash_foam.filter(|_| !self.args.no_drop_rings),
                        camera_in_scene.as_dvec3(),
                        self.sea_time_submitted,
                    )
                });
            let requests = surface.draw(
                &mut frame.graph,
                frame.slot,
                cascades,
                waves,
                &sky,
                WaterSurfaceParams {
                    view_proj: taa_frame.jittered_projection * self.camera.view_rotation(),
                    camera: camera_in_scene.as_dvec3(),
                    sun_dir: self.renderer.sun_dir,
                    sun_radiance: self.renderer.sun_color
                        * (self.renderer.sun_illuminance * exposure),
                    sky_scale: self.renderer.sun_illuminance * exposure,
                    time: self.sea_time_submitted,
                    pixel: 2.0 / (taa_frame.jittered_projection.y_axis.y * extent.height as f32),
                    wakes,
                    clouds: cloud_shadow,
                    cloud_image: cloud_shadow.and(cloud_images).map(|(this, _)| this),
                    splash_foam,
                    sea_water: self.args.sea_water,
                    // The water's own motion vectors into the frame's, made before it when the
                    // sun's shadows are denoised (#172) or the reflections move them: else they
                    // come after, from its depth.
                    previous_from_current: taa_frame.previous_from_current,
                    jitter: taa_frame.jitter,
                    motion: early_motion,
                },
                taa_frame.color,
                targets.depth,
                extent,
            );
            // The island in the water and its shadow on it (#105): the water's mirror rays,
            // traced as the glass's (F, Y), and its shadow rays (J).
            let mirror_rays = self.flags.has(CullFlags::SKY_REFLECTIONS)
                && self.flags.has(CullFlags::RAY_REFLECTIONS);
            if mirror_rays || self.flags.has(CullFlags::SHADOWS) {
                self.renderer.trace_requested(
                    &mut frame.graph,
                    "water/reflections",
                    frame.slot,
                    requests,
                    taa_frame.color,
                    extent,
                    AmbientLight {
                        // The water's own sky (#163): a hit replaces the sky the water drew
                        // there (the clear table under the screen's clouds), which this
                        // subtracts; the clouded table's brighter sky took more than was there.
                        sky: (self.sky_light && !in_space).then_some(sky.light),
                        occlusion: None,
                        probes,
                        wet_ground: None,
                        movers: targets.movers,
                        clouds: None,
                        sun_shadow: None,
                        diffuse_bounce: None,
                        reflection_history: None,
                        lamp_shadows: LampShadows::default(),
                    },
                );
            }
        }
        // The clear glass over the built rooms (D-065's part 4), over the water seen through a
        // window: its mirror rays traced as the water's (F, Y).
        if let Some(glass) = self.glass.as_ref().filter(|_| self.sky_light && !in_space) {
            let projection = taa_frame.jittered_projection;
            let requests = glass.draw(
                &mut frame.graph,
                frame.slot,
                &sky,
                forge_render::GlassParams {
                    view_proj: projection * self.camera.view_rotation(),
                    camera: camera_in_scene,
                    sky_scale: self.renderer.sun_illuminance * exposure,
                    exposure,
                    sun: self.renderer.sun_dir.normalize_or_zero(),
                    // The key light's glint on the panes (#339): the sun's, or at night the
                    // Moon's when it lights the scene; none once below the horizon.
                    sun_light: if self.renderer.sun_dir.y > 0.0 {
                        self.renderer.sun_color * (self.renderer.sun_illuminance * exposure)
                    } else {
                        Vec3::ZERO
                    },
                    probes,
                    // Without probes, what a pane seen from the street mirrors (#464).
                    cubes: if probes.is_none() {
                        self.renderer.cube_light(frame.slot)
                    } else {
                        None
                    },
                    pane_light,
                },
                taa_frame.color,
                targets.depth,
                extent,
            );
            if self.flags.has(CullFlags::SKY_REFLECTIONS)
                && self.flags.has(CullFlags::RAY_REFLECTIONS)
            {
                self.renderer.trace_requested(
                    &mut frame.graph,
                    "glass/reflections",
                    frame.slot,
                    requests,
                    taa_frame.color,
                    extent,
                    AmbientLight {
                        sky: Some(sky.light),
                        occlusion: None,
                        probes,
                        wet_ground: None,
                        movers: targets.movers,
                        clouds: None,
                        sun_shadow: None,
                        diffuse_bounce: None,
                        reflection_history: None,
                        lamp_shadows: LampShadows::default(),
                    },
                );
            }
        }
        // The pictures of light with no surface, over the glass.
        if let Some(holograms) = self.holograms.as_ref() {
            holograms.draw(
                &mut frame.graph,
                frame.slot,
                forge_render::HologramParams {
                    view_proj: taa_frame.jittered_projection * self.camera.view_rotation(),
                    camera: camera_in_scene,
                    exposure,
                    time: self.sea_time,
                },
                taa_frame.color,
                targets.depth,
                extent,
            );
        }
        // The spray where it splashes (#107), over the water and its reflections; and the ground a
        // slipping wheel throws, with or without water (#192: the yard's).
        if let Some(splashes) = &self.splashes {
            let mut sources = self.falls.clone();
            if let Some(barrels) = &self.barrels {
                barrels.splashes(&mut sources);
            }
            // The flood's front and its water striking the walls (#162), the yard's slipping
            // wheels' spray (#192).
            if let Some(running) = self.running.as_mut() {
                running.splashes(&mut sources);
            }
            let projection = taa_frame.jittered_projection;
            reactive = splashes.update(
                &mut frame.graph,
                frame.slot,
                &sources,
                &sky,
                SplashParams {
                    view_proj: projection * self.camera.view_rotation(),
                    camera: camera_in_scene,
                    near: projection.w_axis.z,
                    focal: 0.5 * projection.y_axis.y * extent.height as f32,
                    sun_dir: self.renderer.sun_dir,
                    sun_radiance: self.renderer.sun_color
                        * (self.renderer.sun_illuminance * exposure),
                    sky_scale: self.renderer.sun_illuminance * exposure,
                    wind: self.wind,
                    // The sea's clock, as its waves were given it; without a sea, the same.
                    time: if self.water.is_some() {
                        self.sea_time_submitted
                    } else {
                        self.sea_time as f32
                    },
                    shutter: 0.5 * self.step,
                    tlas: self.scene.rays().map_or(0, |r| r.tlas_address()),
                    sun_rings: targets.rings.map(|r| r.sun()),
                },
                taa_frame.color,
                targets.depth,
                extent,
            );
            let stats = splashes.stats();
            self.splash_peak = self.splash_peak.max(stats.live);
            self.splash_born += u64::from(stats.fresh);
        }
        // The scene's particles (D-064): smoke, dust and embers, over the spray, their reactive
        // mask over its. Under DLSS they draw into a layer laid over its frame after it
        // (`composite_after_upscale`): it takes no reactive mask, and a plume in the frame it
        // upscales stayed in its history. Not with the tank (#156): its water refracts the scene
        // with the particles in it.
        let particles_after = self.dlaa_on
            && self.dlaa.is_some()
            && !self.args.particles_before_dlss
            && liquid_state.is_none();
        let mut particles_deferred = false;
        if let (Some(particles), Some(running)) = (&self.particles, self.running.as_mut()) {
            let time = self.sea_time as f32;
            let mut emitters = Vec::new();
            let mut bursts = Vec::new();
            running.particles(time, particles, &mut emitters, &mut bursts);
            let projection = taa_frame.jittered_projection;
            reactive = particles.update(
                &mut frame.graph,
                frame.slot,
                &emitters,
                &bursts,
                &sky,
                forge_render::ParticleParams {
                    view_proj: projection * self.camera.view_rotation(),
                    camera: camera_in_scene,
                    near: projection.w_axis.z,
                    focal: 0.5 * projection.y_axis.y * extent.height as f32,
                    sun_dir: self.renderer.sun_dir,
                    sun_radiance: self.renderer.sun_color
                        * (self.renderer.sun_illuminance * exposure),
                    sky_scale: self.renderer.sun_illuminance * exposure,
                    exposure,
                    wind: self.wind,
                    time,
                    tlas: self.scene.rays().map_or(0, |r| r.tlas_address()),
                    sun_rings: targets.rings.map(|r| r.sun()),
                    cubes: self.renderer.cube_light(frame.slot),
                    probes,
                    after_upscale: particles_after,
                    frame: self.renderer.frame_address(frame.slot),
                },
                taa_frame.color,
                targets.depth,
                reactive,
                extent,
            );
            particles_deferred = particles_after;
            let stats = particles.stats();
            ctx.profile.counter(stats.line());
            self.particle_peak = self.particle_peak.max(stats.live);
            self.particle_born += u64::from(stats.fresh);
        }
        // The motion vectors, before the tank's water, whose scene behind them an FSR takes. They
        // need only the depth and the cameras. Before the resolve when SIGMA denoised the sun's
        // shadow, which reprojects through them (#172).
        let motion = match early_motion {
            Some(motion) => motion,
            None => self
                .taa
                .motion_vectors(&mut frame.graph, &taa_frame, targets.depth),
        };
        if let Some(h) = hasher {
            h.add(
                &mut frame.graph,
                motion,
                forge_render::debug_hash::HashKind::Float4,
                extent,
            );
        }
        // The movers' own motion over the camera's (#79).
        if early_motion.is_none() && !self.args.no_mover_motion {
            self.renderer.mover_motion(
                &mut frame.graph,
                frame.slot,
                &self.scene,
                &targets,
                motion,
                camera.view_proj,
                taa_frame.previous_from_current,
                taa_frame.jitter,
            );
        }
        if early_motion.is_none() {
            self.renderer.grass_motion(
                &mut frame.graph,
                frame.slot,
                &targets,
                motion,
                camera.view_proj,
                taa_frame.previous_from_current,
                taa_frame.jitter,
            );
        }
        let upscale_camera = forge_render::UpscaleCamera {
            projection: self.camera.projection(ctx.aspect()),
            near: self.camera.near,
            vertical_fov: self.camera.fov_y,
        };
        // The glass tank and its water (#156), over the scene and the sky; its reactive mask for TAA
        // (the spray's, where there is spray, comes first: the tank has none).
        if let (Some(liquid), Some(state)) = (&self.liquid, liquid_state) {
            let background = card.map(|card| {
                card * (self.renderer.sun_illuminance * exposure / std::f32::consts::PI)
            });
            let mut scene = liquid.copy_scene(
                &mut frame.graph,
                background,
                taa_frame.color,
                targets.depth,
                extent,
            );
            if let Some(behind) = self.behind_aa.as_mut().filter(|_| self.taa.enabled) {
                // The same jitter, depth and motion as the frame's, its own history.
                scene = behind.upscale(
                    &mut frame.graph,
                    frame.slot,
                    &TaaFrame {
                        color: scene,
                        ..taa_frame
                    },
                    upscale_camera,
                    targets.depth,
                    motion,
                    None,
                    exposure,
                    self.step,
                );
            }
            let mask = liquid.draw(
                &mut frame.graph,
                state,
                frame.slot,
                &sky,
                LiquidDrawParams {
                    view_proj: taa_frame.jittered_projection * self.camera.view_rotation(),
                    corner: self.liquid_corner - camera_in_scene,
                    sun_dir: self.renderer.sun_dir,
                    sun_radiance: self.renderer.sun_color
                        * (self.renderer.sun_illuminance * exposure),
                    sky_scale: self.renderer.sun_illuminance * exposure,
                    // The bench's background: a dull violet card in the sun.
                    background,
                    camera: camera_in_scene,
                    frame: self.renderer.frame_address(frame.slot),
                    movers: targets.movers,
                    mode: self.liquid_mode,
                },
                scene,
                taa_frame.color,
                targets.depth,
                extent,
            );
            reactive = reactive.or(Some(mask));
        }
        // The scene's fog (D-099), over the HDR scene before it is metered and upscaled.
        if let Some(SceneFog {
            volume,
            boxes,
            lamps: fog_lamps,
            environment,
        }) = &self.fog
        {
            // A cut starts the froxels' history afresh, as TAA's.
            if taa_frame.reset {
                volume.reset_history();
            }
            volume.draw(
                &mut frame.graph,
                frame.slot,
                forge_render::FogParams {
                    view_proj: taa_frame.jittered_projection * self.camera.view_rotation(),
                    camera: camera_in_scene,
                    far: FOG_FAR,
                    sun_dir: self.renderer.sun_dir,
                    sun_color: self.renderer.sun_color,
                    sun_illuminance: self.renderer.sun_illuminance * exposure,
                    anisotropy: environment.map_or(FOG_ANISOTROPY, |e| e.anisotropy),
                    lamp_anisotropy: FOG_ANISOTROPY,
                    lamp_shadows: self.args.fog_lamp_shadows,
                    frame: self.renderer.frame_address(frame.slot),
                    movers: targets.movers,
                    global: environment.and_then(|e| e.global),
                    light_scales: environment.map_or([1.0, 1.0], |e| e.light_scales),
                    ambient: environment
                        .map_or([1.0, 1.0], |e| e.ambient_scales)
                        .map(|a| a * self.args.fog_ambient),
                    probes,
                    sky: Some(sky.light),
                    history: !self.args.no_fog_history,
                    exposure,
                    cull: !self.args.no_fog_cull,
                    distance: environment.and_then(|e| e.distance),
                    sun_rings: targets.rings.map(|r| r.sun()),
                    lamp_atlas: targets.rings.and_then(|r| r.lamp_atlas()),
                    cube_atlas: self.renderer.cube_atlas(),
                },
                boxes,
                fog_lamps,
                targets.depth,
                taa_frame.color,
                extent,
            );
        }
        if metered {
            // Meter the finished HDR scene for the exposure of the frames to come.
            self.meter.measure(
                &mut frame.graph,
                frame.slot,
                taa_frame.color,
                extent,
                exposure,
            );
        }
        // The scene colour as the anti-aliasing takes it, after the glass and the fog (#439: two
        // runs that part there and nowhere before part in those passes, not in DLSS).
        if let Some(h) = hasher {
            h.add(
                &mut frame.graph,
                taa_frame.color,
                forge_render::debug_hash::HashKind::Float4,
                extent,
            );
        }
        let (dlaa_on, fsr_on) = (self.dlaa_on, self.fsr_on);
        let shown = if let Some(dlss) = self.dlaa.as_mut().filter(|_| dlaa_on) {
            // DLAA (D-045): the jittered frame, its depth and motion to DLSS. Not the reactive
            // mask: NVIDIA's guide (3.15) says its current models ignore it and it is not to be
            // given (#360); what DLSS cannot follow needs its own motion vectors.
            dlss.upscale(
                &mut frame.graph,
                ctx.frames_rendered,
                &taa_frame,
                upscale_camera,
                targets.depth,
                motion,
                exposure,
            )?
        } else if let Some(ffx) = self.ffx.as_mut().filter(|_| fsr_on) {
            // AMD's FSR through its DLLs (`--fsr-amd`): FSR 3.1's frame, its clock the run's step.
            ffx.upscale(
                &mut frame.graph,
                &taa_frame,
                upscale_camera,
                targets.depth,
                motion,
                reactive.filter(|_| !self.args.no_reactive),
                exposure,
                self.step,
            )
        } else if let Some(fsr) = self.fsr.as_mut().filter(|_| fsr_on) {
            // FSR 3.1 (D-070): the same frame and the reactive mask to AMD's upscaler. Its clock
            // is the run's step, fixed in scripted runs.
            fsr.upscale(
                &mut frame.graph,
                frame.slot,
                &taa_frame,
                upscale_camera,
                targets.depth,
                motion,
                reactive.filter(|_| !self.args.no_reactive),
                exposure,
                self.step,
            )
        } else {
            // The anti-aliasing off: the frame as drawn, without jitter.
            taa_frame.color
        };
        // The particles' layer over DLSS's frame.
        if particles_deferred && let Some(particles) = &self.particles {
            particles.composite_after_upscale(
                &mut frame.graph,
                frame.slot,
                shown,
                taa_frame.jitter,
                extent,
                output,
            );
        }
        // The image through the tone curve, with bloom drawn from the resolved image: from the
        // jittered frame a light smaller than a pixel made its halo pulse (the owner saw the
        // lamps shimmer at night).
        let bloom = self
            .bloom_on
            .then(|| self.bloom.draw(&mut frame.graph, shown, output));
        let local = local_settings.enabled.then(|| {
            self.local_exposure.build(
                &mut frame.graph,
                shown,
                output,
                local_settings,
                local_middle,
            )
        });
        // `--capture-linear`: the shown image's scene light, saved at the next frame.
        if let Some(path) = &self.args.capture_linear
            && ctx.frames_rendered == self.args.capture_frame
        {
            self.linear_capture = Some(forge_render::linear_capture::LinearCapture::new(
                &ctx.device,
                path.clone(),
                ctx.extent(),
                exposure,
            )?);
        }
        if let Some(capture) = &self.linear_capture {
            capture.declare(&mut frame.graph, shown);
        }
        self.display.draw(
            &mut frame.graph,
            shown,
            frame.target,
            ctx.extent(),
            self.tonemap,
            bloom.map(|b| (b, bloom_share)),
            local,
        );
        if let Some(h) = hasher {
            use forge_render::debug_hash::HashKind;
            h.add(&mut frame.graph, motion, HashKind::Float4, extent);
            h.add(&mut frame.graph, shown, HashKind::Float4, output);
            // The bloom's first level, what the display pass samples (#281).
            if let Some(bloom) = bloom {
                let half = forge_gpu::vk::Extent2D {
                    width: (output.width / 2).max(1),
                    height: (output.height / 2).max(1),
                };
                h.add(&mut frame.graph, bloom, HashKind::Float4, half);
            }
            h.finish(&mut frame.graph);
        }
        Ok(())
    }

    fn title(&mut self, _ctx: &Context) -> Option<String> {
        if self.stats.is_empty() {
            return None;
        }
        let n = self.stats.len() as f64;
        let mean =
            |f: fn(&FrameStats) -> u32| self.stats.iter().map(|s| f64::from(f(s))).sum::<f64>() / n;
        let gpu = self.gpu_ms.iter().sum::<f64>() / self.gpu_ms.len().max(1) as f64;
        let mut frames = std::mem::take(&mut self.frame_ms);
        let (p50, p99) = (percentile(&mut frames, 0.5), percentile(&mut frames, 0.99));
        let title = format!(
            "{} | {} instances, {:.1} M triangles, {:.1} M clusters | {}: drawn {:.0} k instances ({:.0} k hidden; cells {:.1} k listed, {:.1} k hidden whole, {:.2} k opened again), {:.0} k + {:.0} k clusters ({:.0} k in software, {:.1} k left to pass 2; {:.0} k work items, {:.0} k roots), {:.2} M tris | GPU {:.2} ms, frame p50 {p50:.2} p99 {p99:.2} ms",
            self.title,
            self.scene.instance_count,
            self.scene.total_triangles as f64 / 1e6,
            self.scene.instance_meshlets() as f64 / 1e6,
            self.renderer.path().name(),
            mean(|s| s.instances_visible) / 1e3,
            mean(|s| s.instances_occluded) / 1e3,
            mean(|s| s.cells_listed) / 1e3,
            mean(|s| s.cells_deferred) / 1e3,
            mean(|s| s.cells_opened) / 1e3,
            mean(|s| s.meshlets_pass1) / 1e3,
            mean(|s| s.meshlets_pass2) / 1e3,
            mean(|s| s.sw_clusters) / 1e3,
            mean(|s| s.rejected) / 1e3,
            mean(|s| s.work_items) / 1e3,
            mean(|s| s.root_entries) / 1e3,
            mean(|s| s.triangles) / 1e6,
            gpu,
        );
        let title = match self.streaming.last() {
            Some(last) => {
                let frames = self.streaming.len() as f64;
                let uploaded: u32 = self.streaming.iter().map(|s| s.uploaded).sum();
                let wanted = self.streaming.iter().map(|s| s.wanted).max().unwrap_or(0);
                format!(
                    "{title} | pages {} of {} resident, {:.1} uploaded a frame, up to {} wanted",
                    last.resident,
                    last.pool_pages,
                    f64::from(uploaded) / frames,
                    wanted,
                )
            }
            None => title,
        };
        let title = match &mut self.running {
            Some(running) => format!("{title} | {}", running.title()),
            None => title,
        };
        let title = match &mut self.barrels {
            Some(barrels) => format!("{title} | {}", barrels.title()),
            None => title,
        };
        let title = match &mut self.walker {
            Some(walker) => format!("{title} | {}", walker.title()),
            None => title,
        };
        let title = match self.sand.as_mut().filter(|_| self.walker.is_some()) {
            Some(sand) => format!("{title} | {}", sand.title()),
            None => title,
        };
        self.streaming.clear();
        self.stats.clear();
        self.gpu_ms.clear();
        self.title_updates += 1;
        if self.title_updates.is_multiple_of(4) {
            tracing::info!("{title}");
        }
        Some(title)
    }
}

impl Drop for Gallery {
    fn drop(&mut self) {
        let mut frames = std::mem::take(&mut self.run_frame_ms);
        if frames.is_empty() {
            return;
        }
        // `FORGE_FRAME_TIMES=FILE`: every frame's time in order, one a line (ms), to set beside
        // another engine's per-frame log over the same path (D-094's comparison).
        if let Some(path) = std::env::var_os("FORGE_FRAME_TIMES").filter(|p| !p.is_empty()) {
            let text: String = frames.iter().map(|ms| format!("{ms:.3}\n")).collect();
            if let Err(error) = std::fs::write(&path, text) {
                tracing::warn!(%error, "the frame times not written");
            }
        }
        tracing::info!(
            frames = frames.len(),
            p50 = format!("{:.2}", percentile(&mut frames, 0.5)),
            p99 = format!("{:.2}", percentile(&mut frames, 0.99)),
            max = format!("{:.2}", percentile(&mut frames, 1.0)),
            captured = self.capture_frames,
            "frame times (ms) over the run, the frames that saved a capture left out"
        );
        if let Some(cache) = &self.surface_cache {
            tracing::info!(
                most = cache.most_used(),
                pool = forge_render::surface_cache::POOL,
                "the surface cache's entries in use at most over the run (D-088)"
            );
        }
        if let Some(sharc) = &self.sharc {
            tracing::info!(
                most = sharc.most_live(),
                slots = forge_render::sharc::CAPACITY,
                "SHaRC's slots in use at most over the run (D-088)"
            );
        }
        if let Some(splashes) = &self.splashes {
            tracing::info!(
                peak = self.splash_peak,
                born = self.splash_born,
                dropped = splashes.stats().dropped,
                "splashes' drops over the run (live at most, born, no room)"
            );
        }
        if let Some(particles) = &self.particles {
            tracing::info!(
                peak = self.particle_peak,
                born = self.particle_born,
                dropped = particles.stats().dropped,
                "particles over the run (live at most, born, no room)"
            );
        }
    }
}

/// The walk the keys ask of a player (#139) or the island's walker (#196): WASD along the view
/// turned `yaw`, Shift to run; or `--walk`. M/s along the ground, world x and z.
pub fn wished_walk(args: &Args, yaw: f32, input: &Input) -> [f32; 2] {
    if let Some(w) = &args.walk {
        return [w[0], w.get(1).copied().unwrap_or(0.0)];
    }
    let (sin, cos) = yaw.sin_cos();
    let (forward, right) = (Vec2::new(-sin, -cos), Vec2::new(cos, -sin));
    let keys = |k: KeyCode| f32::from(u8::from(input.is_down(k)));
    let wish = forward * (keys(KeyCode::KeyW) - keys(KeyCode::KeyS))
        + right * (keys(KeyCode::KeyD) - keys(KeyCode::KeyA));
    let speed = if input.is_down(KeyCode::ShiftLeft) {
        character::RUN_SPEED
    } else {
        character::WALK_SPEED
    };
    (wish.normalize_or_zero() * speed).to_array()
}

/// The glass tank's line in the log (#156): what is left of the water, where its surface stands
/// against where its volume puts it over the floor, how far its front has run, how fast it moves,
/// how high the water behind the gate stands (its particles' volume over the floor there: with the
/// hole, its fall gives the outflow), how much outflow the pressure solve left (its residual, as a
/// share of what it had to undo, and the worst cell's, m/s), and the digest a replay must match.
fn log_liquid(tick: u64, stats: &LiquidStats, tank: &LiquidTank) {
    let start = tank.water.as_vec3() * tank.cell;
    let volume = start.x * start.y * start.z;
    let level = settled_level(tank, volume);
    let particle = tank.cell.powi(3) / 8.0;
    let behind = tank.gate.map_or(0.0, |g| {
        stats.behind as f32 * particle / (g[0] * tank.size.z)
    });
    tracing::info!(
        tick,
        particles = stats.particles,
        lost = stats.lost,
        level_mm = format!("{:.1}", stats.level * 1e3),
        settled_mm = format!("{:.1}", level * 1e3),
        volume = format!("{:.4}", stats.volume / volume),
        front_mm = format!("{:.0}", stats.front * 1e3),
        height_mm = format!("{:.1}", stats.mean_height * 1e3),
        rms_speed = format!("{:.3}", stats.mean_speed2.sqrt()),
        max_speed = format!("{:.2}", stats.max_speed),
        behind_mm = format!("{:.1}", behind * 1e3),
        residual = format!("{:.4}", stats.residual),
        residual_max = format!("{:.4}", stats.residual_max),
        digest = format!("{:08x}{:08x}", stats.digest[0], stats.digest[1]),
        "liquid"
    );
}

/// Where `volume` of water stands over the tank's floor, less what the blocks in it take as it
/// rises past them.
fn settled_level(tank: &LiquidTank, volume: f32) -> f32 {
    let held = |h: f32| {
        tank.size.x * tank.size.z * h
            - tank
                .obstacles
                .iter()
                .map(|o| {
                    (o.max.x - o.min.x) * (o.max.z - o.min.z) * (h.min(o.max.y) - o.min.y).max(0.0)
                })
                .sum::<f32>()
    };
    if tank.obstacles.is_empty() {
        return volume / (tank.size.x * tank.size.z);
    }
    let (mut low, mut high) = (0.0, tank.size.y);
    for _ in 0..40 {
        let mid = 0.5 * (low + high);
        if held(mid) < volume {
            low = mid;
        } else {
            high = mid;
        }
    }
    0.5 * (low + high)
}

/// The `q` quantile of `values` (sorted in place; 0 when empty).
pub fn percentile(values: &mut [f64], q: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    values
        .get(((values.len().max(1) - 1) as f64 * q).round() as usize)
        .copied()
        .unwrap_or(0.0)
}

/// AMD's FSR through its DLLs (#361) as `--fsr-amd` asks: on any GPU wherever the system has
/// them (the owner, 2026-10-29); loaded only then (the upscaler's DLL is 36 MB, its working set
/// 81 MB at 1080p). FSR 4 where they offer it, else their own choice (their FSR 3.1.6).
pub(crate) fn amd_fsr(
    asked: FsrAmd,
    device: &Arc<forge_gpu::Device>,
    extent: forge_gpu::vk::Extent2D,
) -> Option<forge_render::FfxUpscaler> {
    if asked == FsrAmd::Off {
        return None;
    }
    let Some(dir) = ffx_dir() else {
        if asked == FsrAmd::On {
            tracing::warn!("AMD's FSR DLLs not on the system: Forge's FSR 3.1 instead");
        } else {
            tracing::info!("AMD's FSR DLLs not on the system: Forge's FSR 3.1");
        }
        return None;
    };
    match forge_render::FfxUpscaler::new(
        device,
        &dir,
        forge_render::FsrMode::NativeAa,
        extent,
        forge_gpu::FfxPick::Prefer(4),
    ) {
        Ok(upscaler) => {
            let (versions, running) = upscaler.versions();
            tracing::info!(?versions, running, "AMD's FSR DLLs");
            Some(upscaler)
        }
        Err(error) => {
            if asked == FsrAmd::On {
                tracing::warn!(%error, "AMD's FSR DLLs: Forge's FSR 3.1 instead");
            } else {
                tracing::info!(%error, "AMD's FSR DLLs: Forge's FSR 3.1");
            }
            None
        }
    }
}

/// Where AMD's FSR DLLs are on this system: `FORGE_FFX_DIR` when set, else the first of the
/// executable's directory (a player's install, where the DLLs are expected: they are never
/// published, CREDITS.md) and the SDK's `fsr-sdk/Kits/FidelityFX/signedbin` (git-ignored) that
/// holds the loader.
fn ffx_dir() -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("FORGE_FFX_DIR") {
        return Some(dir.into());
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    let sdk = forge_app::workspace_root_from(env!("CARGO_MANIFEST_DIR"))
        .join("fsr-sdk/Kits/FidelityFX/signedbin");
    beside
        .into_iter()
        .chain([sdk])
        .find(|dir| dir.join(forge_gpu::FFX_LOADER).is_file())
}

/// `volumes` in groups whose footprints touch, each group in their order (#338's check of the
/// probes' region sets): a house's rooms, doorways, reveals and body together, a row of houses
/// sharing walls one group.
fn touching_groups(volumes: &[forge_render::RegionVolume]) -> Vec<Vec<forge_render::RegionVolume>> {
    let boxes: Vec<(glam::Vec2, glam::Vec2)> = volumes
        .iter()
        .map(|v| {
            let lo = v
                .corners
                .iter()
                .fold(glam::Vec2::splat(f32::MAX), |a, &c| a.min(c));
            let hi = v
                .corners
                .iter()
                .fold(glam::Vec2::splat(f32::MIN), |a, &c| a.max(c));
            (lo - 0.05, hi + 0.05)
        })
        .collect();
    let mut parent: Vec<usize> = (0..volumes.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 0..volumes.len() {
        for j in i + 1..volumes.len() {
            let (a, b) = (boxes[i], boxes[j]);
            if a.0.x <= b.1.x && b.0.x <= a.1.x && a.0.y <= b.1.y && b.0.y <= a.1.y {
                let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                parent[ri.max(rj)] = ri.min(rj);
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<forge_render::RegionVolume>> =
        Default::default();
    for (i, v) in volumes.iter().enumerate() {
        groups.entry(root(&mut parent, i)).or_default().push(*v);
    }
    groups.into_values().collect()
}

/// #338's check of the glass's sets (`FORGE_GLASS_SETS`): each set's id, its panes and its key.
struct GlassCheck {
    sets: Vec<(forge_render::PaneSetId, forge_render::GlassPanes, u32)>,
    /// `=toggle` (or `=toggle=K`): the first set (set K) removed at frame 100 and added again
    /// at 150.
    toggle: Option<usize>,
}

/// #338's check of the lamp table (`FORGE_LAMP_TABLE`).
struct LampCheck {
    table: forge_render::lamps::LampTable,
    /// Each set's id and the indices, in the frame's lamps as the scene gives them, it holds.
    sets: Vec<(forge_render::lamps::LampSetId, std::ops::Range<usize>)>,
    /// Each lamp's id in the table, by its index in the frame's lamps.
    ids: Vec<u32>,
    /// The set out (`=toggle=K` between frames 100 and 150), whose lamps stay dark.
    out: Option<usize>,
    toggle: Option<usize>,
}

/// #338's check of a cell's record (`FORGE_CELL_RECORD`): the scene's first house (its touching
/// rooms, the lamps lighting them and the panes over them) given as one streamed cell's sets
/// ([`forge_render::CellSystems`]), the rest by sets beside it.
struct CellCheck {
    /// The frames' lamps by stable ids: the rest's, then the house's.
    table: forge_render::lamps::LampTable,
    /// Per lamp as the scene gives them, its id in the table; `None` for the house's, whose ids
    /// its record gives.
    ids: Vec<Option<u32>>,
    /// The house's lamps, by their index as the scene gives them.
    house: Vec<usize>,
    /// The house's sets.
    sets: forge_render::CellSets,
    /// Its record while it is in.
    record: Option<forge_render::CellRecord>,
    /// `=toggle`: the house out at frame 100 and in again at 150.
    toggle: bool,
}

impl CellCheck {
    /// `lamps` (in the scene's frame) in a table, those lighting `rooms` (the house's) apart.
    fn new(
        lamps: &[forge_render::lamps::Lamp],
        rooms: Vec<forge_render::RegionVolume>,
        toggle: bool,
    ) -> Self {
        let ids_of: Vec<u32> = rooms.iter().map(|v| v.region).collect();
        let house: Vec<usize> = (0..lamps.len())
            .filter(|&i| lamps[i].regions.iter().any(|r| ids_of.contains(r)))
            .collect();
        let rest: Vec<usize> = (0..lamps.len()).filter(|i| !house.contains(i)).collect();
        let mut table = forge_render::lamps::LampTable::new(2 * lamps.len() as u32 + 64);
        let mut ids = vec![None; lamps.len()];
        if !rest.is_empty() {
            let set = table
                .add(&rest.iter().map(|&i| lamps[i]).collect::<Vec<_>>())
                .expect("the table's room");
            let first = table.first(set).expect("the set just added");
            for (k, &i) in rest.iter().enumerate() {
                ids[i] = Some(first + k as u32);
            }
        }
        Self {
            table,
            ids,
            sets: forge_render::CellSets {
                regions: rooms,
                lamps: house.iter().map(|&i| lamps[i]).collect(),
                ..Default::default()
            },
            house,
            record: None,
            toggle,
        }
    }

    /// Lamp `i`'s id in the table (as the scene gives them), the house's while it is in.
    fn id(&self, i: usize) -> Option<u32> {
        match self.ids.get(i).copied().flatten() {
            Some(id) => Some(id),
            None => {
                let k = self.house.iter().position(|&h| h == i)?;
                let set = self.record?.lamps?;
                Some(self.table.first(set)? + k as u32)
            }
        }
    }

    /// Whether pane triangle `t`'s middle stands in one of the house's rooms (padded by half a
    /// metre: the panes lie in their walls).
    fn holds(&self, panes: &forge_render::GlassPanes, t: usize) -> bool {
        let c = (panes.positions[3 * t] + panes.positions[3 * t + 1] + panes.positions[3 * t + 2])
            / 3.0;
        self.sets.regions.iter().any(|v| {
            let lo = v.corners.iter().fold(glam::Vec2::MAX, |a, &p| a.min(p)) - 0.5;
            let hi = v.corners.iter().fold(glam::Vec2::MIN, |a, &p| a.max(p)) + 0.5;
            c.x >= lo.x
                && c.x <= hi.x
                && c.z >= lo.y
                && c.z <= hi.y
                && c.y >= v.floor - 0.5
                && c.y <= v.ceiling + 0.5
        })
    }

    /// The frame's `lamps` into the table where they changed, the house's while it is in.
    fn update(&mut self, lamps: &[forge_render::lamps::Lamp]) {
        for (i, lamp) in lamps.iter().enumerate() {
            if let Some(id) = self.id(i)
                && self.table.lamps()[id as usize] != *lamp
            {
                self.table.set(id, *lamp);
            }
        }
    }
}

/// The lamps a set holds in #338's check.
const LAMP_CHECK_SET: usize = 32;

impl LampCheck {
    /// `lamps` by sets of [`LAMP_CHECK_SET`] in a table twice as large, the rest dark.
    fn new(lamps: &[forge_render::lamps::Lamp], mode: &str) -> Self {
        let mut table = forge_render::lamps::LampTable::new(2 * lamps.len() as u32 + 64);
        let mut check = Self {
            table: forge_render::lamps::LampTable::new(0),
            sets: Vec::new(),
            ids: vec![0; lamps.len()],
            out: None,
            toggle: mode
                .strip_prefix("toggle")
                .map(|k| k.trim_start_matches('=').parse().unwrap_or(0)),
        };
        for start in (0..lamps.len()).step_by(LAMP_CHECK_SET) {
            let range = start..(start + LAMP_CHECK_SET).min(lamps.len());
            let set = table.add(&lamps[range.clone()]).expect("the table's room");
            let first = table.first(set).expect("the set just added");
            for (k, i) in range.clone().enumerate() {
                check.ids[i] = first + k as u32;
            }
            check.sets.push((set, range));
        }
        check.table = table;
        check
    }

    /// Set `k` out of the table; whether it was in.
    fn remove(&mut self, k: usize) -> bool {
        let Some((set, _)) = self.sets.get(k) else {
            return false;
        };
        self.table.remove(*set);
        self.out = Some(k);
        true
    }

    /// Set `k` back in the table, its lamps dark until [`Self::update`] gives them; whether it
    /// was out.
    fn restore(&mut self, k: usize) -> bool {
        if self.out != Some(k) {
            return false;
        }
        let range = self.sets[k].1.clone();
        let Some(set) = self
            .table
            .add(&vec![forge_render::lamps::DARK; range.len()])
        else {
            return false;
        };
        let first = self.table.first(set).expect("the set just added");
        if first != self.ids[range.start] {
            // The glass names the ids it was given.
            tracing::warn!("#338's check: the lamp set came back elsewhere");
        }
        for (k, i) in range.clone().enumerate() {
            self.ids[i] = first + k as u32;
        }
        self.sets[k].0 = set;
        self.out = None;
        true
    }

    /// The frame's `lamps` into the table where they changed, but those of the set out.
    fn update(&mut self, lamps: &[forge_render::lamps::Lamp]) {
        let out = self.out.map(|k| self.sets[k].1.clone());
        for (i, lamp) in lamps.iter().enumerate() {
            if out.as_ref().is_some_and(|r| r.contains(&i)) {
                continue;
            }
            if let Some(&id) = self.ids.get(i)
                && self.table.lamps()[id as usize] != *lamp
            {
                self.table.set(id, *lamp);
            }
        }
    }
}

/// `panes` split by triangle: those `take` names, then the others.
fn split_panes(
    panes: &forge_render::GlassPanes,
    take: impl Fn(usize) -> bool,
) -> (forge_render::GlassPanes, forge_render::GlassPanes) {
    let mut taken = forge_render::GlassPanes::default();
    let mut rest = forge_render::GlassPanes::default();
    for t in 0..panes.triangle_count() {
        let to = if take(t) { &mut taken } else { &mut rest };
        for c in 3 * t..3 * t + 3 {
            to.positions.push(panes.positions[c]);
            to.normals.push(panes.normals[c]);
            to.glow.push(panes.glow[c]);
            to.lamp
                .push(panes.lamp.get(c).copied().unwrap_or(forge_render::NO_LAMP));
            to.pane.push(panes.pane.get(c).copied().unwrap_or(0));
            to.sheer.push(panes.sheer.get(c).copied().unwrap_or(0.0));
            to.curtain
                .push(panes.curtain.get(c).copied().unwrap_or(0.0));
        }
    }
    (taken, rest)
}

/// The panes a set holds in #338's check: ids from `GLASS_CHECK_PANES * k`.
const GLASS_CHECK_PANES: u32 = 256;

/// `panes` as #338's check gives them, by sets of [`GLASS_CHECK_PANES`] ids in the order the
/// triangles come: each set's panes, ids its own from 0, and its key, the first id it holds.
fn glass_check_sets(panes: &forge_render::GlassPanes) -> Vec<(forge_render::GlassPanes, u32)> {
    let mut sets: Vec<(forge_render::GlassPanes, u32)> = Vec::new();
    for t in 0..panes.triangle_count() {
        let id = panes.pane.get(3 * t).copied().unwrap_or(0);
        let key = id / GLASS_CHECK_PANES * GLASS_CHECK_PANES;
        let at = match sets.iter().position(|(_, k)| *k == key) {
            Some(at) => at,
            None => {
                sets.push((forge_render::GlassPanes::default(), key));
                sets.len() - 1
            }
        };
        let set = &mut sets[at].0;
        for c in 3 * t..3 * t + 3 {
            set.positions.push(panes.positions[c]);
            set.normals.push(panes.normals[c]);
            set.glow.push(panes.glow[c]);
            if let Some(&lamp) = panes.lamp.get(c) {
                set.lamp.push(lamp);
            }
            if let Some(&pane) = panes.pane.get(c) {
                set.pane.push(pane - key);
            }
            if let Some(&sheer) = panes.sheer.get(c) {
                set.sheer.push(sheer);
            }
            if let Some(&curtain) = panes.curtain.get(c) {
                set.curtain.push(curtain);
            }
        }
    }
    sets
}

/// Cooks (or loads) `props` in parallel on the job system, logging each prop's DAG; returns
/// the meshes in order and the milliseconds they took together.
fn cook_props(props: &[PropSpec], recook: bool, pages_in_memory: bool) -> (Vec<MeshletMesh>, f64) {
    let cache = forge_core::derived::cache_dir(forge_core::derived::CacheKind::Meshes);
    if recook {
        // Stale files would still match their keys: remove this set's before cooking.
        for spec in props {
            let key = forge_geom::cache::key(&spec.key_text());
            let _ = std::fs::remove_file(forge_geom::cache::path(&cache, &spec.name, key));
        }
    }
    let pool = TaskPool::client();
    // The loading screen's count (`forge_core::activity`): the props cooked or read so far.
    let task = forge_core::activity::begin("cooking", "the props' meshes");
    let total = props.len() as u64;
    let finished = std::sync::atomic::AtomicU64::new(0);
    let mut cooked: Vec<Option<(MeshletMesh, bool, f64)>> = props.iter().map(|_| None).collect();
    pool.scope(|s| {
        for (spec, slot) in props.iter().zip(cooked.iter_mut()) {
            let cache = cache.clone();
            let (task, finished) = (&task, &finished);
            s.spawn(move |_| {
                let spec: &PropSpec = spec;
                let (done, stored) = cook_cached(
                    &cache,
                    &spec.name,
                    &spec.key_text(),
                    spec.cook_options(),
                    pages_in_memory,
                    || spec.generate(),
                );
                if let Err(error) = stored {
                    tracing::warn!(prop = %spec.name, %error, "cooked mesh not cached");
                }
                *slot = Some((done.mesh, done.from_cache, done.ms));
                let n = finished.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                task.progress(n, total);
            });
        }
    });
    let mut total_ms = 0.0;
    let meshes = props
        .iter()
        .zip(cooked)
        .map(|(spec, done)| {
            let (mesh, from_cache, ms) = done.expect("prop cooked");
            let dag = mesh.dag_stats();
            tracing::info!(
                prop = %spec.name,
                triangles = mesh.triangle_count,
                clusters = dag.clusters,
                levels = dag.levels,
                roots = dag.roots,
                fill = %format_args!("{:.2}", dag.fill),
                ms = %format_args!("{ms:.0}"),
                from_cache,
                "prop ready"
            );
            total_ms += ms;
            mesh
        })
        .collect();
    (meshes, total_ms)
}

/// The slimes' four flavours (#179, #180; the physics lab's creatures), the tropical island's
/// (`slime_tint` in its `slime.wgsl`): each slime's prop name (its rows in the material table:
/// the jelly, its eyes, its nucleus) and its tint.
pub const SLIME_FLAVOURS: [(&str, [f32; 3]); 4] = [
    ("lab-slime-mint", [0.25, 0.95, 0.55]),
    ("lab-slime-blue", [0.30, 0.70, 1.00]),
    ("lab-slime-pink", [1.00, 0.55, 0.80]),
    ("lab-slime-yellow", [1.00, 0.85, 0.30]),
];

/// The city's materials (issue #20): what each prop is made of, from textures generated at
/// start-up (512 × 512, tileable, with their mips).
pub struct CityMaterials {
    table: MaterialTable,
    /// The textures the rows sample (a model's own add to them, D-047).
    pub textures: TextureSet,
    /// Row per prop name.
    by_prop: HashMap<&'static str, MaterialId>,
    /// How many rows a prop added by [`Self::add_rows`] has, a row a section (one otherwise).
    row_counts: HashMap<&'static str, u32>,
    /// The albedo and normal maps: rock, concrete, brick, grass.
    sets: [(TextureId, TextureId); 4],
}

/// A standard row over a texture set: the textures times a tint each instance mixes from `a`
/// and `b` by its hash, `scale` metres per repeat, a highlight of Blinn-Phong `power`.
fn textured(
    (albedo, normal): (TextureId, TextureId),
    a: [f32; 3],
    b: [f32; 3],
    scale: f32,
    power: f32,
    specular: f32,
) -> RenderLayer {
    // `--textures` (the owner's question of 2026-10-03: are the textures what looks fuzzy?).
    let mode = TEXTURES.get().copied().unwrap_or_default();
    RenderLayer {
        color_a: a,
        color_b: b,
        albedo_texture: (mode != TextureMode::None).then_some(albedo),
        normal_texture: (mode == TextureMode::Full).then_some(normal),
        texture_scale: scale,
        roughness: RenderLayer::roughness_for_power(power),
        specular,
        ..RenderLayer::default()
    }
}

impl CityMaterials {
    /// The table: every prop's rows and the textures they sample, made on `device`.
    pub fn new(device: &Arc<forge_gpu::Device>) -> Result<Self> {
        let start = Instant::now();
        let mut textures = TextureSet::new(device);
        // Generated in parallel: each set is a few hundred thousand noise lookups per map.
        let pool = TaskPool::client();
        let mut sets: [Option<[TextureData; 2]>; 4] = Default::default();
        pool.scope(|s| {
            for (i, slot) in sets.iter_mut().enumerate() {
                s.spawn(move |_| {
                    *slot = Some(match i {
                        0 => textures::rock(11, 512),
                        1 => textures::concrete(12, 512),
                        2 => textures::brick(13, 512),
                        _ => textures::grass(14, 512),
                    });
                });
            }
        });
        let mut ids = Vec::new();
        for set in sets.iter().flatten() {
            ids.push((textures.add(&set[0])?, textures.add(&set[1])?));
        }
        let [rock, concrete, brick, grass] = [ids[0], ids[1], ids[2], ids[3]];
        let sets = [rock, concrete, brick, grass];
        tracing::info!(
            textures = textures.len(),
            mib = textures.bytes() >> 20,
            ms = start.elapsed().as_millis(),
            "city textures"
        );

        // Their relief (D-107; off with `--no-pom-sets`), the height maps their normal maps were
        // made from.
        let mut relief = Vec::new();
        if POM_SETS.get().copied().unwrap_or(false) {
            for (set, map, depth) in [
                (rock, textures::rock_height(11, 512), 0.03),
                (concrete, textures::concrete_height(12, 512), 0.004),
                (brick, textures::brick_height(13, 512), 0.018),
            ] {
                let texture = textures.add(&map)?;
                relief.push((
                    set.0,
                    forge_core::material::Parallax {
                        texture,
                        depth,
                        top: 1.0,
                        cavity: 0.5,
                    },
                ));
            }
        }
        let mut table = MaterialTable::new();
        let mut add = |name: &str, mut layer: RenderLayer| {
            // Not through hex tiles, and not on a row that leaves its normal map out to stay
            // smooth (the dark glass, a mirror over concrete's colour).
            if !layer.hex_tiling && layer.normal_texture.is_some() {
                layer.parallax = relief
                    .iter()
                    .find(|(albedo, _)| Some(*albedo) == layer.albedo_texture)
                    .map(|&(_, parallax)| parallax);
            }
            table.add(Material::new(name, layer))
        };
        // A building's window panes are its section 1 (`forge_geom::city::GLASS`): each facade row
        // is followed by the row its windows take.
        let windows = RenderLayer {
            color_a: [0.10, 0.13, 0.16],
            color_b: [0.07, 0.09, 0.12],
            roughness: RenderLayer::roughness_for_power(300.0),
            specular: 0.8,
            // Mildly coated panes (issue #56).
            reflectance: 0.08,
            ..RenderLayer::default()
        };
        let grass = add(
            "grass",
            textured(grass, [1.0; 3], [1.1, 1.05, 0.9], 12.0, 6.0, 0.02),
        );
        let brick_red = add(
            "brick (red)",
            textured(brick, [1.0; 3], [1.1, 0.95, 0.9], 2.0, 10.0, 0.04),
        );
        add("brick (red): windows", windows);
        let brick_brown = add(
            "brick (brown)",
            textured(brick, [0.8, 0.8, 0.85], [0.75, 0.7, 0.65], 2.0, 10.0, 0.04),
        );
        add("brick (brown): windows", windows);
        let concrete_grey = add(
            "concrete",
            textured(
                concrete,
                [0.95, 0.95, 0.93],
                [0.8, 0.8, 0.8],
                4.0,
                12.0,
                0.05,
            ),
        );
        add("concrete: windows", windows);
        let plaster_ochre = add(
            "plaster (ochre)",
            textured(
                concrete,
                [1.1, 0.85, 0.5],
                [1.2, 0.75, 0.45],
                3.0,
                10.0,
                0.04,
            ),
        );
        add("plaster (ochre): windows", windows);
        let plaster_cream = add(
            "plaster (cream)",
            textured(
                concrete,
                [1.25, 1.17, 1.0],
                [1.15, 1.12, 1.05],
                3.0,
                10.0,
                0.04,
            ),
        );
        add("plaster (cream): windows", windows);
        let sandstone = add(
            "sandstone",
            textured(
                concrete,
                [1.05, 0.82, 0.58],
                [0.95, 0.78, 0.6],
                2.5,
                10.0,
                0.04,
            ),
        );
        add("sandstone: windows", windows);
        // A coated curtain wall (issue #56): a mirror of the sky and the city, flat, so no normal
        // map (a bumpy mirror would alias).
        let glass = add(
            "dark glass",
            RenderLayer {
                reflectance: 0.3,
                normal_texture: None,
                roughness: RenderLayer::roughness_for_power(300.0),
                ..textured(
                    concrete,
                    [0.18, 0.21, 0.26],
                    [0.15, 0.17, 0.2],
                    6.0,
                    90.0,
                    0.35,
                )
            },
        );
        add("dark glass: windows", windows);
        let stone = add(
            "stone",
            textured(
                concrete,
                [1.1, 1.05, 0.95],
                [1.0, 0.98, 0.92],
                2.0,
                16.0,
                0.06,
            ),
        );
        let marble = add(
            "marble",
            textured(
                concrete,
                [1.5, 1.47, 1.42],
                [1.45, 1.45, 1.45],
                1.5,
                40.0,
                0.15,
            ),
        );
        // The rock texture averages about 0.37: the ballad's two rock colours over that.
        let rock = add(
            "rock",
            RenderLayer {
                cavity: 0.2,
                ..textured(
                    rock,
                    [1.13, 1.08, 1.03],
                    [1.22, 0.89, 0.68],
                    3.0,
                    14.0,
                    0.06,
                )
            },
        );
        let metal = add(
            "painted metal",
            RenderLayer {
                color_a: [0.04, 0.05, 0.045],
                color_b: [0.05, 0.05, 0.05],
                roughness: RenderLayer::roughness_for_power(60.0),
                specular: 0.25,
                ..RenderLayer::default()
            },
        );
        // The physics lab's barrels and balls (#136): red paint and orange rubber.
        let red_paint = add(
            "painted metal (red)",
            RenderLayer {
                color_a: [0.32, 0.045, 0.03],
                color_b: [0.28, 0.05, 0.035],
                roughness: RenderLayer::roughness_for_power(60.0),
                specular: 0.25,
                ..RenderLayer::default()
            },
        );
        let rubber = add(
            "rubber (orange)",
            RenderLayer {
                color_a: [0.62, 0.2, 0.03],
                color_b: [0.55, 0.22, 0.04],
                roughness: RenderLayer::roughness_for_power(20.0),
                specular: 0.04,
                ..RenderLayer::default()
            },
        );
        // The sea scene's (#138): crates of pale wood, logs in their bark, a jetty of grey
        // weathered planks on concrete pillars.
        let crate_wood = add(
            "wood (crate)",
            textured(
                concrete,
                [0.86, 0.62, 0.38],
                [0.78, 0.56, 0.34],
                1.5,
                8.0,
                0.03,
            ),
        );
        let bark = add(
            "bark",
            RenderLayer {
                cavity: 0.15,
                // The rock texture (the name `rock` is its row by now).
                ..textured(
                    sets[0],
                    [0.62, 0.45, 0.32],
                    [0.55, 0.4, 0.3],
                    1.0,
                    6.0,
                    0.02,
                )
            },
        );
        let deck_wood = add(
            "wood (weathered)",
            textured(
                concrete,
                [0.78, 0.72, 0.64],
                [0.72, 0.67, 0.6],
                2.0,
                8.0,
                0.03,
            ),
        );
        // The break scene's (#142): bricks of fired clay, each its own shade between two reds;
        // a gantry painted yellow; a wrecking ball and its chain of dark, worn steel.
        let clay = add(
            "brick (clay)",
            textured(
                concrete,
                [0.46, 0.16, 0.09],
                [0.66, 0.3, 0.17],
                0.6,
                6.0,
                0.03,
            ),
        );
        let yellow_paint = add(
            "painted metal (yellow)",
            RenderLayer {
                color_a: [0.7, 0.45, 0.03],
                color_b: [0.7, 0.45, 0.03],
                roughness: RenderLayer::roughness_for_power(60.0),
                specular: 0.25,
                ..RenderLayer::default()
            },
        );
        let steel = add(
            "steel (dull)",
            RenderLayer {
                color_a: [0.05, 0.05, 0.055],
                color_b: [0.06, 0.058, 0.055],
                roughness: RenderLayer::roughness_for_power(25.0),
                specular: 0.35,
                reflectance: 0.15,
                ..RenderLayer::default()
            },
        );
        // Its column: concrete, and paler and finer where it broke (the pieces' second
        // section).
        let column = add(
            "concrete (column)",
            textured(
                concrete,
                [0.72, 0.72, 0.7],
                [0.64, 0.64, 0.62],
                2.0,
                12.0,
                0.05,
            ),
        );
        add(
            "concrete (column): broken",
            textured(
                concrete,
                [0.88, 0.86, 0.8],
                [0.8, 0.78, 0.73],
                0.7,
                6.0,
                0.02,
            ),
        );
        // The flight's runway (#141): dark asphalt.
        let asphalt = add(
            "asphalt",
            textured(
                concrete,
                [0.24, 0.24, 0.26],
                [0.22, 0.22, 0.24],
                3.0,
                8.0,
                0.03,
            ),
        );
        // The playground's player (#139): a blue body, a dark glossy visor.
        let player_paint = add(
            "painted (blue)",
            RenderLayer {
                color_a: [0.05, 0.16, 0.42],
                color_b: [0.05, 0.16, 0.42],
                roughness: RenderLayer::roughness_for_power(40.0),
                specular: 0.2,
                ..RenderLayer::default()
            },
        );
        // The slimes (#179, #180), the tropical island's in its four flavours: jelly seen
        // through, a little cloudy, each followed by its eyes' row (section 1, black and glossy)
        // and its nucleus's (section 2, the jelly's tint darkened as the island's: 0.42 of it).
        let mut slime_rows = Vec::new();
        for (name, tint) in SLIME_FLAVOURS {
            slime_rows.push(add(
                name,
                RenderLayer {
                    class: ShadingClass::Jelly,
                    // What 0.3 m of it lets through (the island mixed what lies behind with
                    // three quarters of the tint), and its cloud's colour, the tint.
                    color_a: tint.map(|t| 0.25 + 0.75 * t),
                    color_b: tint,
                    // A cloud scattering 0.8 per metre (`bubbles` of a millimetre, as the ice's).
                    bubbles: 0.00053,
                    roughness: RenderLayer::roughness_for_power(400.0),
                    specular: 0.5,
                    reflectance: 0.025,
                    ..RenderLayer::default()
                },
            ));
            add(
                "slime: eyes",
                RenderLayer {
                    color_a: [0.02, 0.02, 0.04],
                    color_b: [0.02, 0.02, 0.04],
                    roughness: RenderLayer::roughness_for_power(300.0),
                    specular: 0.6,
                    ..RenderLayer::default()
                },
            );
            add(
                "slime: nucleus",
                RenderLayer {
                    color_a: tint.map(|t| 0.42 * t),
                    color_b: tint.map(|t| 0.42 * t),
                    ..RenderLayer::default()
                },
            );
        }
        let visor = add(
            "visor",
            RenderLayer {
                color_a: [0.02, 0.02, 0.025],
                color_b: [0.02, 0.02, 0.025],
                roughness: RenderLayer::roughness_for_power(300.0),
                specular: 0.6,
                ..RenderLayer::default()
            },
        );
        // The rocket's (#148), after the others so their numbers stay.
        let white_paint = add(
            "painted (white)",
            RenderLayer {
                color_a: [0.62, 0.62, 0.6],
                color_b: [0.6, 0.6, 0.58],
                roughness: RenderLayer::roughness_for_power(60.0),
                specular: 0.25,
                ..RenderLayer::default()
            },
        );
        // The tank's bench (#156): a floor of 10 cm squares to measure by, a tint a quadrant.
        let squares = textures::checker(512);
        let squares = (textures.add(&squares[0])?, textures.add(&squares[1])?);
        let mut bench =
            |name: &str, tint: [f32; 3]| add(name, textured(squares, tint, tint, 1.0, 20.0, 0.1));
        let bench_blue = bench("bench (blue)", [0.3, 0.45, 0.95]);
        let bench_violet = bench("bench (violet)", [0.62, 0.38, 0.9]);
        let bench_sand = bench("bench (sand)", [0.9, 0.7, 0.38]);
        let bench_green = bench("bench (green)", [0.35, 0.78, 0.42]);
        // The sharpness room (#159): matte white and black in flat colour, and a floor of black and
        // white squares.
        let matte = |c: f32| RenderLayer {
            color_a: [c; 3],
            color_b: [c; 3],
            roughness: RenderLayer::roughness_for_power(4.0),
            specular: 0.02,
            ..RenderLayer::default()
        };
        let room_white = add("matte (white)", matte(0.8));
        let room_black = add("matte (black)", matte(0.03));
        let squares = textures::black_and_white(512);
        let squares = (textures.add(&squares[0])?, textures.add(&squares[1])?);
        let room_floor = add(
            "squares (black and white)",
            textured(squares, [1.0; 3], [1.0; 3], 1.0, 4.0, 0.02),
        );
        // The dogs' paw prints (#167's foot-down events): damp earth, darker than any ground
        // they walk.
        let print = add(
            "paw print (damp earth)",
            RenderLayer {
                color_a: [0.10, 0.075, 0.055],
                color_b: [0.08, 0.06, 0.045],
                roughness: RenderLayer::roughness_for_power(8.0),
                specular: 0.03,
                ..RenderLayer::default()
            },
        );
        // The yard's beds (#185), the prints drawn by their own relief: fresh snow, white with
        // a faint grain and sheen; damp sand, the island's darkened, its grain faint.
        let snow = add(
            "snow (fresh)",
            RenderLayer {
                albedo_texture: None,
                normal_strength: 0.25,
                ..textured(
                    concrete,
                    [0.86, 0.88, 0.92],
                    [0.84, 0.86, 0.91],
                    0.5,
                    6.0,
                    0.06,
                )
            },
        );
        let damp_sand = add(
            "sand (damp)",
            RenderLayer {
                normal_strength: 0.3,
                ..textured(
                    concrete,
                    [0.70, 0.60, 0.43],
                    [0.76, 0.66, 0.48],
                    2.0,
                    10.0,
                    0.04,
                )
            },
        );
        // Mud (#186): dark wet soil with a sheen, its grain faint.
        let mud = add(
            "mud (wet)",
            RenderLayer {
                normal_strength: 0.2,
                ..textured(
                    concrete,
                    [0.34, 0.25, 0.17],
                    [0.38, 0.28, 0.19],
                    1.5,
                    60.0,
                    0.3,
                )
            },
        );
        let mut by_prop = HashMap::from([
            ("lab-floor", concrete_grey),
            ("lab-block", sandstone),
            ("lab-barrel", red_paint),
            ("lab-rock-1", rock),
            ("lab-rock-2", rock),
            ("lab-rock-3", rock),
            ("lab-ball", rubber),
            ("lab-crate", crate_wood),
            ("lab-log", bark),
            ("lab-pillar", concrete_grey),
            ("lab-deck", deck_wood),
            ("lab-slab", concrete_grey),
            ("lab-ramp", deck_wood),
            ("lab-platform", red_paint),
            ("lab-player", player_paint),
            ("lab-visor", visor),
            ("lab-runway", asphalt),
            ("lab-field", grass),
            ("lab-brick", clay),
            ("lab-post", yellow_paint),
            ("lab-beam", yellow_paint),
            ("lab-wrecking-ball", steel),
            ("lab-chain", steel),
            ("lab-column", column),
            ("lab-column-piece", column),
            ("lab-pole", metal),
            ("lab-dam-wall-x", concrete_grey),
            ("lab-dam-wall-z", concrete_grey),
            ("lab-gate", red_paint),
            ("lab-dam-block", concrete_grey),
            ("lab-hut", brick_red),
            ("lab-domino", crate_wood),
            ("lab-bank", sandstone),
            ("lab-bridge-panel", crate_wood),
            ("lab-rocket", white_paint),
            ("lab-rocket-fins", red_paint),
            ("lab-pad", concrete_grey),
            ("lab-rope", bark),
            ("lab-line", white_paint),
            ("lab-tank-table", deck_wood),
            ("lab-tank-bar-x", steel),
            ("lab-tank-bar-y", steel),
            ("lab-tank-bar-z", steel),
            ("lab-tank-gate", red_paint),
            ("lab-tank-wall", red_paint),
            ("lab-tank-shutter", steel),
            ("lab-tank-cube", concrete_grey),
            ("lab-tank-post", concrete_grey),
            ("lab-bench-blue", bench_blue),
            ("lab-bench-violet", bench_violet),
            ("lab-bench-sand", bench_sand),
            ("lab-bench-green", bench_green),
            ("lab-room-floor", room_floor),
            ("lab-room-wall", room_white),
            ("lab-room-side", room_white),
            ("lab-room-target", room_black),
            ("lab-room-board", room_white),
            ("lab-room-board-target", room_black),
            ("lab-openings-floor", concrete_grey),
            ("lab-openings-ceiling", room_white),
            ("lab-openings-south-west", room_white),
            ("lab-openings-south-east", room_white),
            ("lab-openings-sill", room_white),
            ("lab-openings-head", room_white),
            ("lab-openings-north", room_white),
            ("lab-openings-side", room_white),
            ("lab-openings-between", room_white),
            ("lab-openings-lintel", room_white),
            ("lab-openings-north-part", room_white),
            ("lab-openings-south-part", room_white),
            ("lab-step", sandstone),
            ("lab-dog-ramp", deck_wood),
            ("lab-landing", sandstone),
            ("lab-print", print),
            ("lab-snow", snow),
            ("lab-sand", damp_sand),
            ("lab-mud", mud),
            ("terrain", grass),
            ("house-narrow", brick_red),
            ("house-wide", plaster_ochre),
            ("corner-block", brick_brown),
            ("terrace", brick_red),
            ("apartments", plaster_cream),
            ("office", concrete_grey),
            ("hotel", sandstone),
            ("warehouse", concrete_grey),
            ("school", brick_brown),
            ("clinic", plaster_cream),
            ("tower-slim", glass),
            ("tower-wide", concrete_grey),
            ("boulder-1", rock),
            ("boulder-2", rock),
            ("boulder-3", rock),
            ("rubble-1", rock),
            ("rubble-2", rock),
            ("column", marble),
            ("fountain", stone),
            ("lamp-post", metal),
            ("barrel", metal),
            ("island-log", bark),
            ("island-crate", crate_wood),
        ]);
        for ((name, _), row) in SLIME_FLAVOURS.into_iter().zip(slime_rows) {
            by_prop.insert(name, row);
        }
        // The materials' patches (#203): each row as physics reads it, drawn as the lab draws
        // its brick, its planks, its sand (dry: paler), its snow and ice. One record for both
        // (D-007).
        for row in &traction::ROWS {
            let look = match &row.name["lab-mat-".len()..] {
                "brick" => table.get(clay).render,
                "wood" => table.get(deck_wood).render,
                "sand" => RenderLayer {
                    color_a: [0.80, 0.70, 0.52],
                    color_b: [0.86, 0.76, 0.57],
                    ..table.get(damp_sand).render
                },
                "snow" => table.get(snow).render,
                _ => forge_render::material::stock::ice().render,
            };
            let id = table.add(Material {
                physics: row.physics,
                sound: row.sound,
                tags: row.tags,
                ..Material::new(row.name, look)
            });
            by_prop.insert(row.name, id);
        }
        // What the rows sound like (D-007's audio layer, the foley's six surfaces): the rest
        // keep rock's. Rubber rings of nothing: only what it strikes does. The soft ground
        // borrows the nearest, as the traction rows do.
        use forge_core::material::SoundSurface;
        for (rows, surface) in [
            (&[crate_wood, deck_wood, bark][..], Some(SoundSurface::Wood)),
            (
                &[metal, red_paint, yellow_paint, steel][..],
                Some(SoundSurface::Metal),
            ),
            (&[grass, damp_sand, mud][..], Some(SoundSurface::Grass)),
            (&[snow][..], Some(SoundSurface::Gravel)),
            (&[rubber][..], None),
        ] {
            for &row in rows {
                table.get_mut(row).sound.surface = surface;
            }
        }
        Ok(Self {
            table,
            textures,
            by_prop,
            row_counts: HashMap::new(),
            sets,
        })
    }

    /// What `prop`'s row sounds like (D-007): its footsteps and impacts.
    pub fn sound(&self, prop: &str) -> forge_core::material::SoundLayer {
        self.section_sound(prop, 0)
    }

    /// What the row of `prop`'s section `section` sounds like (the rows [`Self::add_rows`] made
    /// for it, in order); the default row's for a prop the table does not know.
    pub fn section_sound(&self, prop: &str, section: u8) -> forge_core::material::SoundLayer {
        self.section_row(prop, section)
            .map_or_else(Default::default, |id| self.table.get(id).sound)
    }

    /// Sets what the row of `prop`'s section `section` sounds like; nothing for a prop the table
    /// does not know.
    pub fn set_section_sound(
        &mut self,
        prop: &str,
        section: u8,
        sound: forge_core::material::SoundLayer,
    ) {
        if let Some(id) = self.section_row(prop, section) {
            self.table.get_mut(id).sound = sound;
        }
    }

    fn section_row(&self, prop: &str, section: u8) -> Option<MaterialId> {
        // A part of a prop, `name@part`, is made of the prop's rows, as [`Self::of`] reads them.
        let prop = prop.split_once('@').map_or(prop, |(whole, _)| whole);
        let first = self.by_prop.get(prop)?;
        let rows = self.row_counts.get(prop).copied().unwrap_or(1);
        (u32::from(section) < rows).then_some(MaterialId(first.0 + u32::from(section)))
    }

    /// The ground in layers (issue #42): uploads `layers` (`texels` a side over `size` metres,
    /// `placement::ground_layers`) and adds the layered row and one row per layer after it,
    /// in `placement::layer` order. The terrain takes the layered row.
    fn ground(&mut self, layers: &[u8], texels: u32, size: f32) -> Result<MaterialId> {
        let map = self
            .textures
            .add_layer_map("ground layers", texels, texels, layers)?;
        let [rock, concrete, brick, grass] = self.sets;
        let ground = self.table.add(Material::new(
            "ground",
            RenderLayer {
                class: ShadingClass::Layered,
                albedo_texture: Some(map),
                texture_scale: size,
                ..RenderLayer::default()
            },
        ));
        let rows = [
            (
                "ground: grass",
                textured(grass, [1.0; 3], [1.1, 1.05, 0.9], 12.0, 6.0, 0.02),
            ),
            (
                "ground: asphalt",
                textured(
                    concrete,
                    [0.2, 0.2, 0.21],
                    [0.2, 0.2, 0.21],
                    5.0,
                    20.0,
                    0.05,
                ),
            ),
            (
                "ground: sidewalk",
                textured(
                    concrete,
                    [0.9, 0.88, 0.85],
                    [0.9, 0.88, 0.85],
                    1.5,
                    12.0,
                    0.04,
                ),
            ),
            (
                "ground: paving",
                textured(
                    brick,
                    [0.78, 0.75, 0.72],
                    [0.78, 0.75, 0.72],
                    1.2,
                    12.0,
                    0.05,
                ),
            ),
            (
                "ground: rock",
                textured(
                    rock,
                    [1.13, 1.08, 1.03],
                    [1.13, 1.08, 1.03],
                    6.0,
                    14.0,
                    0.06,
                ),
            ),
        ];
        assert_eq!(rows.len(), usize::from(placement::layer::COUNT));
        for (name, layer) in rows {
            self.table.add(Material::new(name, layer));
        }
        self.by_prop.insert("terrain", ground);
        Ok(ground)
    }

    /// The island's ground (`docs/demos/island.md`, #96): its layer map (`island_layer`) and a
    /// row per layer after the layered row, for a tropical island rather than the city's
    /// hills: a deeper green, sand on the beaches, wet sand under the sea, and on the steep ground
    /// granite in the hills and limestone on the low land (D-042, #129; one dark rock with
    /// `--no-rock-types`). Then the sea's row, calm water, smooth and dark, for the plane that
    /// stands in for the sea until the water is drawn (D-038, `sea_prop`).
    fn island_ground(
        &mut self,
        layers: &[u8],
        texels: u32,
        size: f32,
        rock_types: bool,
        rock_sites: bool,
    ) -> Result<MaterialId> {
        let map = self
            .textures
            .add_layer_map("island layers", texels, texels, layers)?;
        let [rock, concrete, _, grass] = self.sets;
        // The valleys' own sets (#118), the island's only: generated here, in parallel.
        let start = Instant::now();
        let mut valley_sets: [Option<[TextureData; 2]>; 8] = Default::default();
        TaskPool::client().scope(|s| {
            for (i, slot) in valley_sets.iter_mut().enumerate() {
                s.spawn(move |_| {
                    *slot = Some(match i {
                        0 => textures::gravel(15, 512),
                        1 => textures::scree(16, 512),
                        2 => textures::scrub(17, 512),
                        3 => textures::shingle(18, 512),
                        4 => textures::granite(19, 512),
                        5 => textures::limestone(20, 512),
                        6 => textures::karst(21, 512),
                        _ => textures::grus(22, 512),
                    });
                });
            }
        });
        let mut ids = Vec::new();
        for set in valley_sets.iter().flatten() {
            ids.push((self.textures.add(&set[0])?, self.textures.add(&set[1])?));
        }
        let [
            gravel,
            scree,
            scrub,
            shingle,
            granite,
            limestone,
            karst,
            grus,
        ] = [
            ids[0], ids[1], ids[2], ids[3], ids[4], ids[5], ids[6], ids[7],
        ];
        tracing::info!(
            ms = start.elapsed().as_millis(),
            "island textures: gravel, scree, scrub, shingle, granite, limestone, karst and grus"
        );
        let ground = self.table.add(Material::new(
            "island ground",
            RenderLayer {
                class: ShadingClass::Layered,
                albedo_texture: Some(map),
                texture_scale: size,
                // The layers' edges wander by a texel (4 m) instead of stepping along the map's
                // grid (#106).
                cavity: 1.0,
                // The sand's top follows the drawn ground's height, not the map's texels: they
                // drew it in teeth along the coast (#106).
                contour: Some(
                    LayerContour::new(
                        island_layer::SAND,
                        &[
                            island_layer::GRASS,
                            island_layer::DRY_GRASS,
                            island_layer::LUSH_GRASS,
                            island_layer::RIVERBANK,
                        ],
                        world().layers.sand_below,
                        world().layers.sand_wander,
                    )
                    // The other beaches' tops follow it too (#128).
                    .with_others(&[island_layer::SHINGLE]),
                ),
                ..RenderLayer::default()
            },
        ));
        let rows = [
            (
                "island: grass",
                textured(
                    grass,
                    [0.72, 0.9, 0.55],
                    [0.82, 0.98, 0.62],
                    12.0,
                    6.0,
                    0.02,
                ),
            ),
            (
                "island: sand",
                textured(
                    concrete,
                    [0.86, 0.76, 0.56],
                    [0.94, 0.85, 0.66],
                    2.0,
                    10.0,
                    0.04,
                ),
            ),
            (
                "island: seabed",
                textured(
                    concrete,
                    [0.5, 0.45, 0.34],
                    [0.56, 0.5, 0.38],
                    2.0,
                    10.0,
                    0.04,
                ),
            ),
            (
                "island: rock",
                if rock_types {
                    // The hills' granite (D-042, #129): grey to pink, specked, smooth slabs.
                    textured(
                        granite,
                        [0.52, 0.48, 0.44],
                        [0.6, 0.55, 0.5],
                        7.0,
                        16.0,
                        0.05,
                    )
                } else {
                    textured(rock, [0.3, 0.3, 0.29], [0.38, 0.37, 0.35], 6.0, 14.0, 0.05)
                },
            ),
            (
                // Water over a dark bed, as the sea's row: the rivers' stand-in (D-038).
                "island: stream",
                RenderLayer {
                    color_a: [0.02, 0.045, 0.05],
                    color_b: [0.025, 0.05, 0.055],
                    roughness: RenderLayer::roughness_for_power(200.0),
                    specular: 0.5,
                    reflectance: 0.02,
                    ..RenderLayer::default()
                },
            ),
            (
                "island: dry grass",
                textured(grass, [0.9, 0.88, 0.55], [0.98, 0.94, 0.6], 12.0, 6.0, 0.02),
            ),
            (
                "island: lush grass",
                textured(grass, [0.55, 0.8, 0.45], [0.62, 0.88, 0.5], 12.0, 6.0, 0.02),
            ),
            (
                // The rivers' banks (D-041's riparian strip): reeds, sedges and shrubs, a deeper
                // and bluer green than the lush grass, the grass's texture at a coarser scale.
                "island: riverbanks",
                textured(grass, [0.36, 0.55, 0.3], [0.42, 0.63, 0.33], 7.0, 6.0, 0.02),
            ),
            (
                // Dark wet mud under the lakes: fine silt and what the plants left.
                "island: lake bed",
                textured(
                    concrete,
                    [0.2, 0.18, 0.14],
                    [0.26, 0.23, 0.17],
                    2.0,
                    10.0,
                    0.04,
                ),
            ),
            (
                // Cobbles and gravel in the steeper rivers' beds, a little glossy, a shade lighter than the
                // island's dark rock (#118).
                "island: gravel",
                textured(
                    gravel,
                    [0.45, 0.45, 0.44],
                    [0.5, 0.48, 0.45],
                    2.5,
                    18.0,
                    0.06,
                ),
            ),
            (
                // Scree at the foot of the valleys' walls: the broken rock, paler than the walls' (#118).
                "island: scree",
                textured(scree, [0.4, 0.4, 0.39], [0.46, 0.45, 0.43], 4.0, 14.0, 0.05),
            ),
            (
                // Scrub on the steep ground: the shrubs' clumps over stony soil (#118).
                "island: scrub",
                textured(scrub, [1.0, 1.0, 1.0], [1.1, 1.08, 0.95], 16.0, 6.0, 0.02),
            ),
            (
                // Silty sand on the deltas' fans under the lakes' shallows (#120): greyer and
                // darker than the beaches', lighter than the lakes' mud.
                "island: lake sand",
                textured(
                    concrete,
                    [0.46, 0.43, 0.34],
                    [0.52, 0.48, 0.38],
                    2.0,
                    10.0,
                    0.04,
                ),
            ),
            (
                // Shingle on the headlands' beaches (#128): rounded grey, blue-grey and brown
                // pebbles on coarse sand, that glint when wet.
                "island: shingle",
                textured(
                    shingle,
                    [0.66, 0.68, 0.7],
                    [0.74, 0.76, 0.78],
                    1.0,
                    20.0,
                    0.07,
                ),
            ),
            (
                // Limestone on the low ground's steep faces and the sea cliffs (D-042, #129):
                // pale cream-grey, pitted.
                "island: limestone",
                textured(
                    limestone,
                    [0.58, 0.58, 0.57],
                    [0.66, 0.65, 0.62],
                    6.0,
                    10.0,
                    0.04,
                ),
            ),
            (
                // Karst pavement on the limestone's driest gentler ground (#129): pale blocks a
                // metre or two across, moss in the fissures between them.
                "island: karst",
                textured(
                    karst,
                    [0.36, 0.36, 0.35],
                    [0.42, 0.42, 0.4],
                    9.0,
                    10.0,
                    0.04,
                ),
            ),
            (
                // Grus on the granite's gentle ground near its outcrops (#135): coarse buff
                // sand of feldspar, quartz and mica, small pieces of granite lying on it.
                "island: grus",
                textured(
                    grus,
                    [0.56, 0.53, 0.49],
                    [0.62, 0.58, 0.53],
                    3.0,
                    12.0,
                    0.04,
                ),
            ),
        ];
        assert_eq!(rows.len(), usize::from(island_layer::COUNT));
        for (name, layer) in rows {
            // Hex tiling (#66) on every textured row: grass, sand and rock are stochastic, and
            // the rock's 6 m repeat showed as a grid on the island's steep slopes.
            let hex_tiling = layer.albedo_texture.is_some();
            self.table.add(Material::new(
                name,
                RenderLayer {
                    hex_tiling,
                    ..layer
                },
            ));
        }
        self.by_prop.insert("island", ground);
        let sea = self.table.add(Material::new(
            "island: sea",
            RenderLayer {
                color_a: [0.015, 0.05, 0.07],
                color_b: [0.02, 0.06, 0.08],
                roughness: RenderLayer::roughness_for_power(400.0),
                specular: 0.5,
                reflectance: 0.02,
                ..RenderLayer::default()
            },
        ));
        self.by_prop.insert("sea", sea);
        // The island's boulders and rubble: the same dark volcanic rock, not the city's pale
        // stone, with the city rock's cavity darkening.
        let boulders = self.table.add(Material::new(
            "island: boulders",
            RenderLayer {
                cavity: 0.2,
                ..textured(
                    rock,
                    [0.34, 0.33, 0.31],
                    [0.42, 0.39, 0.35],
                    3.0,
                    14.0,
                    0.06,
                )
            },
        ));
        for prop in [
            "boulder-1",
            "boulder-2",
            "boulder-3",
            "rubble-1",
            "rubble-2",
        ] {
            self.by_prop.insert(prop, boulders);
        }
        // The island's own stones (#130), in its granite and its limestone, and the rivers'
        // boulders in the granite they were carried down from.
        if rock_sites {
            let stones = |name, rock, a, b| {
                Material::new(
                    name,
                    RenderLayer {
                        cavity: 0.2,
                        ..textured(rock, a, b, 3.0, 16.0, 0.05)
                    },
                )
            };
            let granite = self.table.add(stones(
                "island: granite stones",
                granite,
                [0.52, 0.48, 0.44],
                [0.6, 0.55, 0.5],
            ));
            let limestone = self.table.add(stones(
                "island: limestone stones",
                limestone,
                [0.5, 0.5, 0.48],
                [0.58, 0.57, 0.54],
            ));
            for (i, (name, _, _)) in ISLAND_STONES.iter().enumerate() {
                let rock = if i < GRANITE_STONES {
                    granite
                } else {
                    limestone
                };
                self.by_prop.insert(name, rock);
            }
            for (i, (name, _, _)) in ISLAND_COBBLES.iter().enumerate() {
                let rock = if i < GRANITE_COBBLES {
                    granite
                } else {
                    limestone
                };
                self.by_prop.insert(name, rock);
            }
        }
        Ok(ground)
    }

    /// The row `prop` is made of (the default grey for a prop the table does not know). A part
    /// of a prop, `name@part` (the island's tiles), is made of the prop's.
    pub fn of(&self, prop: &str) -> MaterialId {
        let prop = prop.split_once('@').map_or(prop, |(whole, _)| whole);
        self.by_prop
            .get(prop)
            .copied()
            .unwrap_or(MaterialTable::DEFAULT)
    }

    /// Gives every mesh its prop's row and hands the table and the textures to the scene.
    /// Adds `rows` one after the other, the first for `prop`: a mesh with sections draws
    /// section `s` with the row `s` after its own (a model's materials, #138).
    pub fn add_rows(&mut self, prop: &'static str, rows: Vec<(String, RenderLayer)>) {
        self.row_counts.insert(prop, rows.len() as u32);
        if let Some(first) = self.add_row_block(rows) {
            self.by_prop.insert(prop, first);
        }
    }

    /// Adds `rows` one after the other, as [`Self::add_rows`] does, for meshes that take their
    /// first row's id rather than a prop's name (a species' plants, #296); none when `rows` is
    /// empty.
    pub fn add_row_block(&mut self, rows: Vec<(String, RenderLayer)>) -> Option<MaterialId> {
        let mut first = None;
        for (name, layer) in rows {
            let id = self.table.add(Material::new(&name, layer));
            first.get_or_insert(id);
        }
        first
    }

    /// The table's rows as the GPU reads them, over its textures (which [`Self::apply`] hands
    /// the scene): what an impostor's bake draws its mesh with (D-075 step 4).
    pub fn gpu_rows(&self) -> Vec<forge_render::material::GpuMaterial> {
        forge_render::material::gpu_rows(&self.table, Some(&self.textures))
    }

    /// The table and its textures into `builder`, and each prop's row: the mesh `ids[k]` of
    /// `props[k]` drawn with its name's.
    pub fn apply(self, builder: &mut MeshletSceneBuilder, props: &[PropSpec], ids: &[MeshId]) {
        for (spec, &id) in props.iter().zip(ids) {
            builder.set_mesh_material(id, self.of(&spec.name));
        }
        builder.set_materials(&self.table, Some(self.textures));
    }
}

/// The props a run draws (the city's twenty and its terrain, or the gallery's twenty), cooked
/// or loaded from the cache, and the milliseconds the props took summed.
pub struct Cooked {
    /// The meshes, in the props' order.
    pub meshes: Vec<MeshletMesh>,
    /// Milliseconds they took, summed.
    pub ms: f64,
}

/// Cooks (or loads) the props of this run: the start-up's CPU work, which runs behind the
/// loading screen (issue #25).
fn cook(args: &Args, scenario: Option<&dyn Scenario>) -> Cooked {
    let props = if let Some(scenario) = scenario {
        scenario.props()
    } else if args.island.is_some() {
        // The island, the sea around it and the rocks on it (`docs/demos/island.md`).
        island_props(args)
    } else {
        let mut props = city_props();
        if !args.gallery {
            props.push(PropSpec {
                name: "terrain".to_owned(),
                kind: PropKind::Terrain(Terrain::city()),
            });
        }
        props
    };
    // The streamed city keeps its pages on the GPU only (issue #36).
    let pages_in_memory = args.gallery || scenario.is_some() || args.stream_pool == 0;
    let (meshes, ms) = cook_props(&props, args.recook, pages_in_memory);
    Cooked { meshes, ms }
}

/// `--fsr-amd`: when AMD's FSR DLLs take the frame under `r.aa fsr`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum FsrAmd {
    /// Wherever the system has the DLLs, on any GPU.
    #[default]
    Auto,
    /// As `Auto`, with a warning where the system hasn't them (the path's test).
    On,
    /// Never: Forge's FSR 3.1.
    Off,
}

/// `--textures`: what the props' procedural textures keep, to compare.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
enum TextureMode {
    /// The colour and the relief (normal) maps.
    #[default]
    Full,
    /// The colour map alone: flat surfaces.
    Flat,
    /// Neither: each material's plain colours.
    None,
}

/// Set once from `--textures` before the materials are made.
static TEXTURES: std::sync::OnceLock<TextureMode> = std::sync::OnceLock::new();
/// Set once from `--no-pom-sets` before the materials are made: whether the sets take their relief.
static POM_SETS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// The island's rivers as the water draws them ([`island_ribbons`]), in the sea's frame.
struct IslandRivers {
    /// The tributaries first.
    rivers: Vec<Vec<WaterRiverPoint>>,
    /// Where they meet the sea.
    mouths: Vec<WaterMouth>,
    stones: Vec<WaterStone>,
    lakes: Vec<WaterLake>,
    /// The steps' falls that splash (#107).
    falls: Vec<SplashSource>,
}

/// The island's rivers as the water draws them (#105, D-038's rivers), in the sea's frame (the
/// field centred on the origin), the tributaries first, where they meet the sea, and the steps'
/// falls that splash (#107).
fn island_ribbons(height: &Field2<f32>) -> IslandRivers {
    let start = Instant::now();
    let IslandWater {
        ribbons,
        channels,
        lakes,
    } = island_water(height);
    let half = (0.5 * height.extent()) as f32;
    // Each step's fall (#122), in a few pieces across: where its sheet meets the pool below, its
    // line bowed downstream as the water draws it (`lip_shift`) and the sheet thrown on by the
    // speed over the lip for the time it falls.
    const PIECES: usize = 4;
    let step_falls: Vec<SplashSource> = ribbons
        .iter()
        .flat_map(|r| r.steps.iter().map(move |s| (r, s)))
        .enumerate()
        .flat_map(|(i, (r, s))| {
            let (lip, foot) = (r.points[s.lip as usize], r.points[s.foot as usize]);
            let down = Vec2::from(foot.direction);
            let side = Vec2::new(-down.y, down.x);
            let thrown = lip.speed * (2.0 * s.drop as f32 / 9.81).sqrt();
            (0..PIECES).map(move |k| {
                // The piece's middle, -1 at the right bank (seen downstream) to 1 at the left.
                let u = foot.half_width * ((k as f32 + 0.5) / PIECES as f32 * 2.0 - 1.0);
                let bow = forge_procgen::lip_shift(lip.lip, f64::from(u / foot.reach.max(1e-3)));
                let at = Vec2::from(foot.position) + side * u + down * (bow as f32 + thrown);
                SplashSource::Fall {
                    foot: Vec3::new(at.x - half, foot.level, at.y - half),
                    downstream: down,
                    half_width: foot.half_width / PIECES as f32,
                    drop: s.drop as f32,
                    speed: lip.speed,
                    depth: lip.depth,
                    seed: ((i * PIECES + k) as u32).wrapping_mul(0x9e37_79b9) ^ 0x5eed_fa11,
                }
            })
        })
        .collect();
    let points = ribbons.iter().flat_map(|r| &r.points);
    let widest = points
        .clone()
        .fold(0.0_f32, |m, p| m.max(2.0 * p.half_width));
    let steepest = points.clone().fold(0.0_f32, |m, p| m.max(p.grade));
    let deepest = points.clone().fold(0.0_f32, |m, p| m.max(p.depth));
    let fast = points.clone().filter(|p| p.speed >= 2.5).count();
    // Where the largest river (the last drawn) meets the sea, for placing a view.
    let mouth = ribbons
        .last()
        .and_then(|r| r.points.last())
        .map_or([0.0; 2], |p| [p.position[0] - half, p.position[1] - half]);
    // Views down a few rivers, 20 m upstream of a point halfway down, 3 m over the water or the
    // ground there: the largest, and the tenth, the twentieth and the thirtieth from it.
    let views: Vec<String> = [1, 10, 20, 30]
        .iter()
        .filter_map(|&k| ribbons.len().checked_sub(k))
        .map(|r| {
            let points = &ribbons[r].points;
            // Among the points the river had before its steps (#122), which they don't move.
            let unstepped = points.iter().filter(|p| p.key != u32::MAX);
            let p = *unstepped
                .clone()
                .nth(unstepped.count() / 2)
                .expect("a point");
            let (dx, dz) = (p.direction[0], p.direction[1]);
            let at = [p.position[0] - 20.0 * dx, p.position[1] - 20.0 * dz];
            let ground = channels.height_at(height, f64::from(at[0]), f64::from(at[1])) as f32;
            let y = p.unstepped.max(ground) + 3.0;
            let yaw = (-dx).atan2(-dz).to_degrees();
            format!(
                "{:.0},{y:.1},{:.0},{yaw:.1},-10",
                at[0] - half,
                at[1] - half
            )
        })
        .collect();
    tracing::info!(views = %views.join("  "), "views down the rivers (--view)");
    // The largest confluence (the largest tributary, which ends over the sea's level and not in
    // a lake), from 25 m back up it and 8 m over its water; and the largest river's head.
    let view_from = |p: &forge_procgen::RibbonPoint, back: f32, up: f32| {
        let (dx, dz) = (p.direction[0], p.direction[1]);
        let at = [p.position[0] - back * dx, p.position[1] - back * dz];
        let ground = channels.height_at(height, f64::from(at[0]), f64::from(at[1])) as f32;
        let yaw = (-dx).atan2(-dz).to_degrees();
        format!(
            "{:.0},{:.1},{:.0},{yaw:.1},-20",
            at[0] - half,
            p.unstepped.max(ground) + up,
            at[1] - half
        )
    };
    let confluence = ribbons
        .iter()
        .rev()
        .find(|r| {
            let end = r.points[r.points.len() - 1];
            end.level > 0.05 && r.lake_runs.is_empty()
        })
        .map_or_else(String::new, |r| {
            view_from(&r.points[r.points.len().saturating_sub(4)], 15.0, 8.0)
        });
    let head = ribbons
        .last()
        .map_or_else(String::new, |r| view_from(&r.points[8], 25.0, 6.0));
    tracing::info!(%confluence, %head, "a confluence and a head (--view)");
    // Where the water hands over: the largest river running into a lake, and the largest river
    // running into the sea, from 30 m back up it and 4 m over its water.
    let into_lake = ribbons
        .iter()
        .rev()
        .find_map(|r| Some((r, r.lake_runs.first()?[0] as usize)))
        .map_or_else(String::new, |(r, k)| view_from(&r.points[k], 30.0, 4.0));
    let into_sea = ribbons
        .last()
        .and_then(|r| Some((r, forge_procgen::sea_mouth(&r.points)?)))
        .map_or_else(String::new, |(r, k)| view_from(&r.points[k], 30.0, 4.0));
    // And the gentlest mouth of a river 6 m wide or more (its water's fall over its last 100 m),
    // where no white water hides the handover to the sea and the plume (the largest river's
    // reaches it in a cascade).
    let gentle_sea = ribbons
        .iter()
        .filter_map(|r| {
            let k = forge_procgen::sea_mouth(&r.points)?;
            let last = &r.points[k.saturating_sub(25)..=k];
            let fall = last.iter().map(|p| p.slope).sum::<f32>() / last.len() as f32;
            (r.points[k].half_width >= 3.0).then_some((fall, r, k))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or_else(String::new, |(_, r, k)| view_from(&r.points[k], 30.0, 4.0));
    tracing::info!(%into_lake, %into_sea, %gentle_sea, "where the rivers hand over (--view)");
    // Under the sea (#108): out from the largest river's mouth along its course to where the
    // floor lies 8 m deep, 3 m under the sea's level, looking back to the shore across the floor
    // and up at the surface.
    let under_sea = ribbons
        .last()
        .and_then(|r| Some(r.points[forge_procgen::sea_mouth(&r.points)?]))
        .and_then(|p| {
            let (dx, dz) = (p.direction[0], p.direction[1]);
            let at = (0..250)
                .map(|i| {
                    let s = 4.0 * i as f32;
                    [p.position[0] + s * dx, p.position[1] + s * dz]
                })
                .find(|at| {
                    channels.height_at(height, f64::from(at[0]), f64::from(at[1])) <= -8.0
                })?;
            let yaw = dx.atan2(dz).to_degrees();
            let (x, z) = (at[0] - half, at[1] - half);
            Some(format!(
                "{x:.0},-3.0,{z:.0},{yaw:.1},-10  {x:.0},-3.0,{z:.0},{yaw:.1},40"
            ))
        })
        .unwrap_or_default();
    tracing::info!(%under_sea, "under the sea (--view)");
    // Up a steep river from 2 m over its water, 40 m downstream of the steepest point of a river
    // 5 m wide or more (#113: from low, the water far up a valley).
    let up_valley = ribbons
        .iter()
        .flat_map(|r| r.points.iter())
        .filter(|p| p.half_width >= 2.5 && p.fade > 0.99)
        .max_by(|a, b| a.grade.total_cmp(&b.grade))
        .map_or_else(String::new, |p| {
            let (dx, dz) = (p.direction[0], p.direction[1]);
            let at = [p.position[0] + 40.0 * dx, p.position[1] + 40.0 * dz];
            let ground = channels.height_at(height, f64::from(at[0]), f64::from(at[1])) as f32;
            let yaw = dx.atan2(dz).to_degrees();
            format!(
                "{:.0},{:.1},{:.0},{yaw:.1},4",
                at[0] - half,
                ground + 2.0,
                at[1] - half
            )
        });
    tracing::info!(%up_valley, "up a steep river from low (--view)");
    // How far the water stands under its banks: the channel's depth less the water's (as it
    // was before the steps, #122, whose pools stand lower by design).
    let freeboard = points
        .clone()
        .map(|p| p.bank - p.unstepped)
        .fold(0.0_f32, f32::max);
    let cut_over_2_m = points
        .clone()
        .filter(|p| p.key != u32::MAX && p.bank - p.unstepped > 2.0)
        .count();
    // How steeply each river reaches the sea (#109): its water's fall over its last 160 m before
    // its mouth, the widest first, and how many fall over 5 % and over 10 % (a rapid's share).
    let mut falls: Vec<(f32, f32)> = ribbons
        .iter()
        .filter_map(|r| {
            let k = forge_procgen::sea_mouth(&r.points)?;
            let (mut back, mut run) = (k, 0.0_f32);
            while back > 0 && run < 160.0 {
                let (a, b) = (r.points[back - 1].position, r.points[back].position);
                run += (a[0] - b[0]).hypot(a[1] - b[1]);
                back -= 1;
            }
            (run > 0.0).then_some((
                2.0 * r.points[k].half_width,
                (r.points[back].level - r.points[k].level) / run,
            ))
        })
        .collect();
    falls.sort_by(|a, b| b.0.total_cmp(&a.0));
    let fall_list = falls
        .iter()
        .map(|(w, f)| format!("{w:.0}m {:.0}%", 100.0 * f))
        .collect::<Vec<_>>()
        .join(" ");
    tracing::info!(
        mouths = falls.len(),
        over_5_pct = falls.iter().filter(|f| f.1 > 0.05).count(),
        over_10_pct = falls.iter().filter(|f| f.1 > 0.1).count(),
        width_and_fall = %fall_list,
        "the rivers' last 160 m to the sea"
    );
    // The rivers' reaches by D-041's types (their water's slope): steps and pools in a V valley
    // over 4 %, rapids on a bench from 2 to 4 %, a floodplain under 2 %; in the hills (over
    // 20 m) and on the plain.
    let reaches = |hills: bool| {
        let mut count = [0_usize; 3];
        for p in ribbons
            .iter()
            .flat_map(|r| &r.points)
            .filter(|p| p.fade > 0.5 && p.key != u32::MAX && (p.unstepped > 20.0) == hills)
        {
            count[usize::from(p.grade <= 0.04) + usize::from(p.grade < 0.02)] += 1;
        }
        format!(
            "{} V, {} bench, {} floodplain",
            count[0], count[1], count[2]
        )
    };
    tracing::info!(
        hills = %reaches(true),
        plain = %reaches(false),
        "the rivers' reaches (points over 4 %, 2-4 %, under 2 %)"
    );
    // The steep reaches' steps and pools (#122): how many, how far apart in the river's widths,
    // how high; and the highest on a river 5 m wide or more, from 15 m down its pool and 3 m
    // over its water, looking up at the fall.
    let steps: Vec<(&forge_procgen::Ribbon, &forge_procgen::Step)> = ribbons
        .iter()
        .flat_map(|r| r.steps.iter().map(move |s| (r, s)))
        .collect();
    if !steps.is_empty() {
        let count = steps.len() as f64;
        let widths = steps.iter().map(|(_, s)| s.spacing / s.width).sum::<f64>() / count;
        let drop = steps.iter().map(|(_, s)| s.drop).sum::<f64>() / count;
        let highest = steps.iter().map(|(_, s)| s.drop).fold(0.0, f64::max);
        let view = steps
            .iter()
            .filter(|(_, s)| s.width >= 5.0)
            .max_by(|a, b| a.1.drop.total_cmp(&b.1.drop))
            .map_or_else(String::new, |(r, s)| {
                let p = r.points[s.foot as usize];
                let (dx, dz) = (p.direction[0], p.direction[1]);
                let at = [p.position[0] + 15.0 * dx, p.position[1] + 15.0 * dz];
                let yaw = dx.atan2(dz).to_degrees();
                format!(
                    "{:.0},{:.1},{:.0},{yaw:.1},-5",
                    at[0] - half,
                    p.level + 3.0,
                    at[1] - half
                )
            });
        tracing::info!(
            steps = steps.len(),
            rivers = ribbons.iter().filter(|r| !r.steps.is_empty()).count(),
            spacing_widths = %format_args!("{widths:.2}"),
            drop_m = %format_args!("{drop:.2}"),
            highest_m = %format_args!("{highest:.2}"),
            %view,
            "the steep rivers' steps and pools (--view)"
        );
    }
    tracing::info!(
        rivers = ribbons.len(),
        largest_mouth = %format_args!("{:.0},{:.0}", mouth[0], mouth[1]),
        points = points.clone().count(),
        widest_m = %format_args!("{widest:.1}"),
        deepest_m = %format_args!("{deepest:.2}"),
        steepest = %format_args!("{steepest:.2}"),
        points_over_2_5_m_s = fast,
        most_under_its_banks_m = %format_args!("{freeboard:.1}"),
        points_over_2_m_under = cut_over_2_m,
        refined_cells = channels.refined().len(),
        ms = start.elapsed().as_millis(),
        "island rivers"
    );
    // The confluences' rounded corners (#119), and the four largest tributaries' junctions from
    // 40 m over their corners.
    let corners: Vec<&forge_procgen::Corner> = ribbons.iter().flat_map(|r| &r.corners).collect();
    let radii = corners.iter().map(|c| c.radius);
    let mean_radius = radii.clone().sum::<f64>() / corners.len().max(1) as f64;
    let views: Vec<String> = ribbons
        .iter()
        .rev()
        .filter(|r| !r.corners.is_empty())
        .take(4)
        .map(|r| {
            let n = r.corners.len() as f64;
            let mean = |i: usize| r.corners.iter().map(|c| c.tip[i]).sum::<f64>() / n;
            let level = r.corners.iter().map(|c| c.level[1]).sum::<f64>() / n;
            format!(
                "{:.0},{:.0},{:.0},0,-89",
                mean(0) - f64::from(half),
                level + 40.0,
                mean(1) - f64::from(half)
            )
        })
        .collect();
    tracing::info!(
        junctions = ribbons.iter().filter(|r| !r.corners.is_empty()).count(),
        corners = corners.len(),
        mean_radius_m = %format_args!("{mean_radius:.1}"),
        largest_radius_m = %format_args!("{:.1}", radii.fold(0.0, f64::max)),
        views = %views.join("  "),
        "the confluences' corners rounded (--view)"
    );
    // Where the rivers meet the sea, and where they run into a lake or out of one: from there the
    // sea's or the lake's water carries their flow on, or draws it in.
    let mouth = |p: &forge_procgen::RibbonPoint| WaterMouth {
        position: [p.position[0] - half, p.position[1] - half],
        direction: p.direction,
        half_width: p.half_width,
        speed: p.speed,
        white: 0.0,
        back: 0.0,
    };
    // How much of a river runs white over its last 16 m before the sea: the rapids' share of
    // `river_frag_main` (`water.slang`), by its fall and its speed.
    let smoothstep = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let white = |points: &[forge_procgen::RibbonPoint], k: usize| {
        points[k.saturating_sub(4)..=k]
            .iter()
            .map(|p| smoothstep(0.06, 0.2, p.slope) * smoothstep(1.5, 3.0, p.speed))
            .fold(0.0, f32::max)
    };
    // How far back from the mouth at point `k` (against `direction`) the river's water reaches:
    // along its channel, its points walked away from the mouth (up the river, or down it from a
    // lake's outlet), while each lies further back than the last and its middle within its half
    // width of the line, at most 200 m. A straight band of a brook's water 200 m long had crossed
    // a lake where its channel turned away (#152).
    let back = |points: &[forge_procgen::RibbonPoint], k: usize, up: bool, direction: [f32; 2]| {
        let from = points[k].position;
        let mut reach = 0.0_f32;
        let mut at = k;
        while reach < 200.0 {
            let next = if up {
                at.checked_sub(1)
            } else {
                (at + 1 < points.len()).then_some(at + 1)
            };
            let Some(next) = next else { break };
            let p = &points[next];
            let d = [p.position[0] - from[0], p.position[1] - from[1]];
            let behind = -(d[0] * direction[0] + d[1] * direction[1]);
            let across = (d[0] * direction[1] - d[1] * direction[0]).abs();
            if behind <= reach || across > p.half_width {
                break;
            }
            reach = behind;
            at = next;
        }
        reach.min(200.0)
    };
    let mut mouths: Vec<WaterMouth> = ribbons
        .iter()
        .filter_map(|r| {
            let k = forge_procgen::sea_mouth(&r.points)?;
            Some(WaterMouth {
                white: white(&r.points, k),
                back: back(&r.points, k, true, r.points[k].direction),
                ..mouth(&r.points[k])
            })
        })
        .collect();
    let sea_mouths = mouths.len();
    for r in &ribbons {
        for &[k, last] in &r.lake_runs {
            // The speed the river comes in at: the point before the lake's.
            let (k, last) = (k as usize, last as usize);
            let before = r.points[k.saturating_sub(1)];
            mouths.push(WaterMouth {
                speed: before.speed,
                back: back(&r.points, k, true, r.points[k].direction),
                ..mouth(&r.points[k])
            });
            // And where it runs out (#120): the lake's water drawn into the river, the river's
            // own in a cone back into the lake, so the two meet as one water past the lip.
            if let Some(out) = r.points.get(last + 1) {
                let direction = [-out.direction[0], -out.direction[1]];
                mouths.push(WaterMouth {
                    direction,
                    speed: -out.speed,
                    back: back(&r.points, last + 1, false, direction),
                    ..mouth(out)
                });
            }
        }
    }
    let spacing = height.spacing as f32;
    // Views of the three largest lakes' outlets, from 25 m over the water 20 m south of them,
    // looking down at where the river leaves.
    let mut by_size: Vec<&forge_procgen::LakeWater> = lakes.iter().collect();
    by_size.sort_by_key(|l| std::cmp::Reverse(l.mask.iter().filter(|&&m| m).count()));
    let outlets: Vec<String> = by_size
        .iter()
        .take(3)
        .map(|l| {
            let (x, z) = (
                l.outlet[0] as f32 * spacing - half,
                l.outlet[1] as f32 * spacing - half,
            );
            format!("{x:.0},{:.1},{:.0},0,-45", l.level + 25.0, z + 20.0)
        })
        .collect();
    tracing::info!(views = %outlets.join("  "), "the largest lakes' outlets (--view)");
    // Where the two largest rivers through a lake run into it and out of it (#120): the first
    // point of a run in a lake, and the lip past it, where the water falls from the lake's
    // level; from 40 m up the river (into it) or down it (out of it), 12 m over the water,
    // looking at the junction.
    let junction = |p: &forge_procgen::RibbonPoint, downstream: bool| {
        let (dx, dz) = (p.direction[0], p.direction[1]);
        let back = if downstream { -40.0 } else { 40.0 };
        let at = [p.position[0] - back * dx, p.position[1] - back * dz];
        let yaw = if downstream {
            dx.atan2(dz)
        } else {
            (-dx).atan2(-dz)
        };
        format!(
            "{:.0},{:.1},{:.0},{:.1},-20",
            at[0] - half,
            p.level + 12.0,
            at[1] - half,
            yaw.to_degrees()
        )
    };
    let (mut into, mut out_of) = (Vec::new(), Vec::new());
    for r in ribbons.iter().rev() {
        for &[first, last] in &r.lake_runs {
            if first > 0 && into.len() < 2 {
                into.push(junction(&r.points[first as usize], false));
            }
            let lake = r.points[last as usize].level;
            if let Some(p) = r.points[last as usize..]
                .iter()
                .find(|p| p.level < lake - 0.05)
                && out_of.len() < 2
            {
                out_of.push(junction(p, true));
            }
        }
    }
    tracing::info!(
        into = %into.join("  "),
        out_of = %out_of.join("  "),
        "rivers into and out of the lakes (--view)"
    );
    // The rivers' deltas (#120): their fans' lengths, and the two longest from 40 m back up the
    // river, 12 m over the lake, looking down it at the fan, and from 70 m over the fan's middle.
    let mut deltas: Vec<&forge_procgen::Delta> =
        ribbons.iter().flat_map(|r| r.deltas.iter()).collect();
    deltas.sort_by(|a, b| b.length.total_cmp(&a.length));
    let half_m = f64::from(half);
    let delta_views: Vec<String> = deltas
        .iter()
        .take(2)
        .map(|d| {
            let back = [d.apex[0] - 40.0 * d.down[0], d.apex[1] - 40.0 * d.down[1]];
            let yaw = (-d.down[0]).atan2(-d.down[1]).to_degrees();
            let mid = [
                d.apex[0] + 0.5 * d.length * d.down[0],
                d.apex[1] + 0.5 * d.length * d.down[1],
            ];
            format!(
                "{:.0},{:.1},{:.0},{yaw:.1},-20  {:.0},{:.1},{:.0},0,-89",
                back[0] - half_m,
                d.level + 12.0,
                back[1] - half_m,
                mid[0] - half_m,
                d.level + 70.0,
                mid[1] - half_m,
            )
        })
        .collect();
    tracing::info!(
        deltas = deltas.len(),
        fans_m = %deltas.iter().map(|d| format!("{:.0}", d.length)).collect::<Vec<_>>().join(" "),
        views = %delta_views.join("  "),
        "the rivers' deltas into the lakes (--view)"
    );
    // The bars in the large mouths at the sea (#127): per mouth with bars, how many and the
    // longest's length; and the two largest such mouths from 40 m back up the river from the
    // bars' upstream tip, 15 m over the water, and from straight over the bars' middle.
    let barred: Vec<&forge_procgen::Ribbon> = ribbons
        .iter()
        .rev()
        .filter(|r| !r.bars.is_empty() && r.split.is_none())
        .collect();
    let bar_views: Vec<String> = barred
        .iter()
        .take(2)
        .map(|r| {
            let (b, n) = (r.bars[0], r.bars.len() as f64);
            let mid = r.bars.iter().fold([0.0; 2], |m, b| {
                [m[0] + b.centre[0] / n, m[1] + b.centre[1] / n]
            });
            let length = r.bars.iter().fold(0.0_f64, |m, b| m.max(2.0 * b.half[0]));
            let back = 0.5 * length + 40.0;
            let at = [mid[0] - back * b.down[0], mid[1] - back * b.down[1]];
            let yaw = (-b.down[0]).atan2(-b.down[1]).to_degrees();
            format!(
                "{:.0},{:.1},{:.0},{yaw:.1},-20  {:.0},{:.1},{:.0},0,-89",
                at[0] - half_m,
                b.level[0] + 15.0,
                at[1] - half_m,
                mid[0] - half_m,
                b.level[1] + 1.2 * length,
                mid[1] - half_m,
            )
        })
        .collect();
    tracing::info!(
        mouths = barred.len(),
        bars = %barred
            .iter()
            .map(|r| {
                let longest = r.bars.iter().fold(0.0_f64, |m, b| m.max(2.0 * b.half[0]));
                format!("{}x{longest:.0}m", r.bars.len())
            })
            .collect::<Vec<_>>()
            .join(" "),
        views = %bar_views.join("  "),
        "the bars in the large mouths (--view)"
    );
    // The confluences' bars (#119's polish): how many, and the three largest from 25 m back up
    // the river from their head, 10 m over the water, and from straight over them.
    let mut confluence_bars: Vec<forge_procgen::Bar> = ribbons
        .iter()
        .flat_map(|r| r.confluence_bars.iter().copied())
        .collect();
    confluence_bars.sort_by(|a, b| (b.half[0] * b.half[1]).total_cmp(&(a.half[0] * a.half[1])));
    let confluence_views: Vec<String> = confluence_bars
        .iter()
        .take(3)
        .map(|b| {
            let back = 0.6 * b.half[0] + 25.0;
            let at = [
                b.centre[0] - back * b.down[0],
                b.centre[1] - back * b.down[1],
            ];
            let yaw = (-b.down[0]).atan2(-b.down[1]).to_degrees();
            format!(
                "{:.0}m:{:.0},{:.1},{:.0},{yaw:.1},-20  {:.0},{:.1},{:.0},0,-89",
                2.0 * b.half[0],
                at[0] - half_m,
                b.level[0] + 10.0,
                at[1] - half_m,
                b.centre[0] - half_m,
                b.level[1] + 4.0 * b.half[0],
                b.centre[1] - half_m,
            )
        })
        .collect();
    tracing::info!(
        bars = confluence_bars.len(),
        views = %confluence_views.join("  "),
        "the bars past the confluences (--view)"
    );
    // The distributaries (#127): each one's length and width at its mouth, and views of each from
    // 30 m over where it leaves its river, looking down it, and from straight over its middle.
    let branches: Vec<String> = ribbons
        .iter()
        .filter(|r| r.split.is_some())
        .map(|r| {
            let (first, last) = (&r.points[0], &r.points[r.points.len() - 1]);
            let mid = &r.points[r.points.len() / 2];
            let length = r.points.len() as f64 * forge_procgen::RibbonParams::island().step;
            let yaw = (-f64::from(first.direction[0]))
                .atan2(-f64::from(first.direction[1]))
                .to_degrees();
            let back = 40.0;
            let (lx, ly) = (f64::from(last.direction[0]), f64::from(last.direction[1]));
            format!(
                "{length:.0}m x {:.0}m: {:.0},{:.1},{:.0},{yaw:.1},-25  {:.0},{:.1},{:.0},0,-89  \
                 {:.0},{:.1},{:.0},{:.1},-20",
                2.0 * last.half_width,
                f64::from(first.position[0]) - back * f64::from(first.direction[0]) - half_m,
                first.level + 30.0,
                f64::from(first.position[1]) - back * f64::from(first.direction[1]) - half_m,
                f64::from(mid.position[0]) - half_m,
                mid.level + 0.8 * length as f32,
                f64::from(mid.position[1]) - half_m,
                f64::from(last.position[0]) + 50.0 * lx - half_m,
                12.0,
                f64::from(last.position[1]) + 50.0 * ly - half_m,
                lx.atan2(ly).to_degrees(),
            )
        })
        .collect();
    tracing::info!(
        distributaries = branches.len(),
        views = %branches.join("  "),
        "the large rivers' distributaries (--view)"
    );
    let lakes: Vec<WaterLake> = lakes
        .iter()
        .map(|l| WaterLake {
            level: l.level,
            depth: l.depth,
            origin: [
                l.first[0] as f32 * spacing - half,
                l.first[1] as f32 * spacing - half,
            ],
            size: l.size,
            mask: l.mask.clone(),
        })
        .collect();
    // Views of the three largest, from 30 m over the water past the south edge of the mask,
    // looking north across it.
    let mut largest: Vec<&WaterLake> = lakes.iter().collect();
    largest.sort_by_key(|l| std::cmp::Reverse(l.mask.iter().filter(|&&m| m).count()));
    let views: Vec<String> = largest
        .iter()
        .take(3)
        .map(|l| {
            let x = l.origin[0] + 0.5 * l.size[0] as f32 * spacing;
            let z = l.origin[1] + (l.size[1] as f32 + 4.0) * spacing;
            format!("{x:.0},{:.1},{z:.0},0,-15", l.level + 30.0)
        })
        .collect();
    // And under the largest (#108): at its deepest sample, halfway down its depth, looking up
    // at its surface and across its floor.
    let under = largest
        .first()
        .and_then(|l| {
            let at = |k: usize| {
                let (i, j) = (k % l.size[0] as usize, k / l.size[0] as usize);
                [
                    l.origin[0] + i as f32 * spacing,
                    l.origin[1] + j as f32 * spacing,
                ]
            };
            let ground = |p: [f32; 2]| {
                channels.height_at(height, f64::from(p[0] + half), f64::from(p[1] + half)) as f32
            };
            let deepest = (0..l.mask.len())
                .filter(|&k| l.mask[k])
                .map(at)
                .min_by(|a, b| ground(*a).total_cmp(&ground(*b)))?;
            let y = 0.5 * (l.level + ground(deepest));
            Some(format!(
                "{:.0},{y:.1},{:.0},0,25  {:.0},{y:.1},{:.0},0,-20",
                deepest[0], deepest[1], deepest[0], deepest[1]
            ))
        })
        .unwrap_or_default();
    tracing::info!(
        lakes = lakes.len(),
        sea_mouths,
        lake_mouths = mouths.len() - sea_mouths,
        // How far their water reaches back up their channels (#152): how many fall short of
        // 200 m, and the shortest.
        mouths_back_short = mouths.iter().filter(|m| m.back < 200.0).count(),
        shortest_back_m = %format_args!(
            "{:.0}",
            mouths.iter().map(|m| m.back).fold(f32::INFINITY, f32::min)
        ),
        views = %views.join("  "),
        %under,
        "the island's lakes (--view)"
    );
    let rivers: Vec<Vec<WaterRiverPoint>> = ribbons
        .iter()
        .map(|r| {
            r.points
                .iter()
                .zip(forge_procgen::bar_spans(r))
                .map(|(p, bars)| WaterRiverPoint {
                    position: [p.position[0] - half, p.position[1] - half],
                    level: p.level,
                    direction: p.direction,
                    half_width: p.half_width,
                    cover: p.cover,
                    reach: p.reach,
                    depth: p.depth,
                    bank: p.bank,
                    speed: p.speed,
                    slope: p.slope,
                    foam: p.foam,
                    lip: p.lip,
                    fade: p.fade,
                    ground: p.ground,
                    bars,
                })
                .collect()
        })
        .collect();
    // The stones, by the index of their point among every river's points.
    let mut first = Vec::with_capacity(ribbons.len());
    let mut count = 0u32;
    for r in &ribbons {
        first.push(count);
        count += r.points.len() as u32;
    }
    let stones: Vec<WaterStone> = island_stones(height, &ribbons, &channels)
        .iter()
        .map(|s| WaterStone {
            position: [s.position[0] as f32 - half, s.position[1] as f32 - half],
            waterline: s.waterline() as f32,
            radius: s.radius as f32,
            point: first[s.ribbon as usize] + s.point,
        })
        .collect();
    // A view of the stone in the fastest water that breaks it: 10 m upstream, 2.5 m over the
    // water, looking down the river at it.
    let points: Vec<&WaterRiverPoint> = rivers.iter().flatten().collect();
    let stone_view = stones
        .iter()
        .filter(|s| s.waterline > 0.4)
        .max_by(|a, b| {
            points[a.point as usize]
                .speed
                .total_cmp(&points[b.point as usize].speed)
        })
        .map_or_else(String::new, |s| {
            let p = points[s.point as usize];
            let (dx, dz) = (p.direction[0], p.direction[1]);
            let yaw = (-dx).atan2(-dz).to_degrees();
            format!(
                "{:.0},{:.1},{:.0},{yaw:.1},-14",
                s.position[0] - 10.0 * dx,
                p.level + 2.5,
                s.position[1] - 10.0 * dz
            )
        });
    // A view of the fastest water on a 2–4 % slope, where the standing waves are: 12 m upstream
    // and 3 m over the water, looking down the river.
    let rapids_view = points
        .iter()
        .filter(|p| (0.02..=0.04).contains(&p.slope) && p.fade > 0.99)
        .max_by(|a, b| a.speed.total_cmp(&b.speed))
        .map_or_else(String::new, |p| {
            let (dx, dz) = (p.direction[0], p.direction[1]);
            let yaw = (-dx).atan2(-dz).to_degrees();
            format!(
                "{:.0},{:.1},{:.0},{yaw:.1},-14 ({:.1} m/s)",
                p.position[0] - 12.0 * dx,
                p.level + 3.0,
                p.position[1] - 12.0 * dz,
                p.speed
            )
        });
    tracing::info!(
        stones = stones.len(),
        breaking_the_water = stones.iter().filter(|s| s.waterline > 0.0).count(),
        mouths = mouths.len(),
        stone_view = %stone_view,
        rapids_view = %rapids_view,
        "the rivers' stones and mouths"
    );
    IslandRivers {
        rivers,
        mouths,
        stones,
        lakes,
        falls: step_falls,
    }
}

/// The shore's wave trains (#105): the breeze's swell as three periods around its peak (the
/// swell cascade centres on 7.3 s), heights in deep water.
const SHORE_TRAINS: [ShoreTrain; 3] = [
    ShoreTrain {
        period: 9.0,
        height: 0.9,
    },
    ShoreTrain {
        period: 7.0,
        height: 0.6,
    },
    ShoreTrain {
        period: 12.0,
        height: 0.5,
    },
];
/// Metres a bin of the trains' tables, and the bins: 4 km out.
const SHORE_BIN: f64 = 4.0;
const SHORE_BINS: usize = 1024;

/// The walker's props, the island's last: its capsule and its visor (#196).
const ISLAND_WALKER_PROPS: usize = 2;

/// One field of a GPU cascade's sample.
type FieldOf = fn(&forge_render::WaterSample) -> f32;

/// The sea's start-up check (issue #105): every cascade the GPU transformed, read back and
/// compared field by field with the CPU's `Ocean::surface` at the same time. Each field's
/// largest difference over its largest magnitude; it passes under 10⁻³, the precision of the
/// half floats the images keep.
fn water_check(
    device: &Arc<forge_gpu::Device>,
    water: &WaterCascades,
    oceans: &[Ocean],
    time: f32,
) -> Result<()> {
    let mut worst = 0.0_f32;
    let mut fields = Vec::new();
    for (c, ocean) in oceans.iter().enumerate() {
        let gpu = water.read_fields(device, c)?;
        let cpu = ocean.surface(f64::from(time));
        let pairs: [(&str, &[f32], FieldOf); 6] = [
            ("height", &cpu.height.data, |s| s.height),
            ("dx", &cpu.dx.data, |s| s.dx),
            ("dy", &cpu.dy.data, |s| s.dy),
            ("slope_x", &cpu.slope_x.data, |s| s.slope_x),
            ("slope_y", &cpu.slope_y.data, |s| s.slope_y),
            ("jacobian", &cpu.jacobian.data, |s| s.jacobian),
        ];
        for (name, reference, get) in pairs {
            let scale = reference.iter().fold(1e-6_f32, |m, v| m.max(v.abs()));
            let error = gpu
                .iter()
                .zip(reference)
                .map(|(g, r)| (get(g) - r).abs())
                .fold(0.0_f32, f32::max);
            worst = worst.max(error / scale);
            fields.push(format!("{c}/{name} {error:.1e} of {scale:.2}"));
        }
    }
    if worst < 1e-3 {
        tracing::info!(time, worst = %format_args!("{worst:.1e}"), fields = %fields.join(", "), "water check passed: the GPU's cascades agree with the CPU's surface");
    } else {
        tracing::warn!(time, worst = %format_args!("{worst:.1e}"), fields = %fields.join(", "), "water check FAILED: a GPU cascade departs from the CPU's surface");
    }
    Ok(())
}

/// The metered exposure's compensation without `--exposure-compensation` or a look's (#220): a
/// stop, as AgX's punchy look darkens the mid-tones.
const EXPOSURE_COMPENSATION: f32 = 1.0;

/// The metered exposure's compensation (D-089): `--exposure-compensation`'s, else the scene's
/// look's by day (the Bistro keyed between its authors' two pictures), else the shared stop. A
/// run that starts at night keeps the shared stop.
fn metered_compensation(flag: Option<f32>, look: Option<f32>, by_night: bool) -> f32 {
    flag.or(look.filter(|_| !by_night))
        .unwrap_or(EXPOSURE_COMPENSATION)
}

/// The meter's band in a look with local exposure (#275): from a quarter of the metered samples
/// up, not half, so that indoors the lit walls alone do not set the exposure.
const LOOK_METER_BAND: (f32, f32) = (0.25, 0.95);

/// Local exposure's contrast under middle grey in such a look (#275; 0.7 by default).
const LOOK_SHADOW_CONTRAST: f32 = 0.55;

/// The key an open daylit scene meters at, a share of level ground's luminance under the sun
/// and the sky as a white ground would give it (`AutoExposure::daylight`). Measured on the
/// village's views at noon (2026-10-31): its green in the sun 0.15, the view over its wood 0.06,
/// its main street with the houses' shade 0.04, inside the wood 0.015 to 0.02. The street's: a
/// street keeps its exposure, the wood's shade is kept darker.
const DAYLIGHT_KEY: f32 = 0.04;

/// `--meter-band`: two fractions in 0..1, `LOW,HIGH`, the first below the second.
fn parse_sea_water(text: &str) -> std::result::Result<forge_render::SeaWater, String> {
    forge_render::SeaWater::named(text).ok_or_else(|| {
        let names: Vec<&str> = forge_render::SeaWater::NAMED
            .iter()
            .map(|(n, _)| *n)
            .collect();
        format!("`{text}`: one of {}", names.join(", "))
    })
}

fn parse_pair(text: &str) -> std::result::Result<(f32, f32), String> {
    let parts: Vec<f32> = text
        .split(',')
        .map(|p| p.trim().parse::<f32>().map_err(|e| e.to_string()))
        .collect::<std::result::Result<_, _>>()?;
    match parts[..] {
        [low, high] if (0.0..high).contains(&low) && high <= 1.0 => Ok((low, high)),
        _ => Err(format!(
            "`{text}`: two fractions LOW,HIGH with 0 <= LOW < HIGH <= 1"
        )),
    }
}

/// `--local-exposure-contrast`: two contrasts `SHADOWS,HIGHLIGHTS`, each in [0, 1] (1 leaves that side
/// as it is).
fn parse_contrasts(text: &str) -> std::result::Result<(f32, f32), String> {
    let parts: Vec<f32> = text
        .split(',')
        .map(|p| p.trim().parse::<f32>().map_err(|e| e.to_string()))
        .collect::<std::result::Result<_, _>>()?;
    match parts[..] {
        [shadows, highlights]
            if (0.0..=1.0).contains(&shadows) && (0.0..=1.0).contains(&highlights) =>
        {
            Ok((shadows, highlights))
        }
        _ => Err(format!(
            "`{text}`: two contrasts SHADOWS,HIGHLIGHTS, each between 0 and 1"
        )),
    }
}

/// Where the camera starts: the scene's own (`Scenario::camera`), the island's first view, the
/// gallery's or the city's; or `--view`.
fn start_camera(args: &Args, scene_camera: Option<FlyCamera>) -> Result<FlyCamera> {
    let mut camera = if let Some(camera) = scene_camera {
        camera
    } else if args.island.is_some() {
        island_camera()
    } else if args.gallery {
        FlyCamera {
            position: Vec3::new(0.0, 70.0, 230.0),
            pitch: -0.3,
            speed: 40.0,
            ..FlyCamera::default()
        }
    } else {
        // Over the city's south edge, looking north along a street.
        FlyCamera {
            position: Vec3::new(10.0, 45.0, 1260.0),
            pitch: -0.12,
            speed: 80.0,
            ..FlyCamera::default()
        }
    };
    if let Some(v) = &args.view {
        anyhow::ensure!(v.len() == 5, "--view takes x,y,z,yaw,pitch");
        camera.position = Vec3::new(v[0], v[1], v[2]);
        camera.yaw = v[3].to_radians();
        camera.pitch = v[4].to_radians();
    }
    Ok(camera)
}

/// The streamed scene loads the cut from where the camera starts before its first frame (#121):
/// a fixed view then streams nothing, and the capture batch can draw the island's 2 m ground.
fn set_start_view(
    builder: &mut MeshletSceneBuilder,
    ctx: &Setup,
    args: &Args,
    origin: forge_render::CellPos,
    camera: &FlyCamera,
) {
    if args.no_lod {
        return; // without the LOD cut nothing is wanted past the roots
    }
    builder.set_start_view(StartView {
        position: origin.offset(camera.position),
        p11: camera.projection(ctx.aspect()).y_axis.y,
        near: camera.near,
        viewport_height: ctx.extent().height,
        lod_threshold_px: args.lod_error,
    });
}

/// The island's first view (#96): on its south coast looking inland, 25 m over the water
/// 150 m off the beach due south of the centre, found in the field (the first sample above
/// 1 m walking north from the domain's south edge), so it holds for any seed. From farther out,
/// the whole island: `--view 0,300,6800,0,-0.08`.
fn island_camera() -> FlyCamera {
    let beach = island_beach();
    let camera = FlyCamera {
        position: Vec3::new(0.0, 25.0, (beach + 150.0) as f32),
        pitch: 0.03,
        speed: 60.0,
        ..FlyCamera::default()
    };
    tracing::info!(
        beach_z = %format_args!("{beach:.0}"),
        camera = %format_args!("{:.0},{:.0},{:.0}", camera.position.x, camera.position.y, camera.position.z),
        "island first view (--view takes x,y,z,yaw,pitch in degrees)"
    );
    camera
}

/// The island's southern beach on its middle line (x = 0): the scene's z of the southmost sample
/// there over 1 m, where the land begins (the camera starts 150 m off it; a bare `--walker`
/// stands on it, #196).
fn island_beach() -> f64 {
    let height = island_heights();
    let n = height.size;
    let half = height.extent() * 0.5;
    (0..n)
        .rev()
        .find(|&j| height.get(n / 2, j) > 1.0)
        .map_or(0.0, |j| f64::from(j) * height.spacing - half)
}

/// The island's props, in the order `build_island` reads them: the island's tiles, the sea around
/// it, the city's boulders (the same cache files as the city's) for the stones in its rivers,
/// then its own stones (#130), granite then limestone; or with `--no-rock-sites`, the city's
/// boulders and rubble for all its rocks.
fn island_props(args: &Args) -> Vec<PropSpec> {
    let mut props = island_tiles();
    props.push(sea_prop());
    props.extend(city_props().into_iter().filter(|p| match p.kind {
        PropKind::Boulder { .. } => world().layers.rock_sites.is_none(),
        PropKind::Rubble { .. } => world().layers.rock_sites.is_none(),
        _ => false,
    }));
    if !world().layers.rock_sites.is_none() {
        props.extend(island_stone_props(args.stone_normals));
        props.extend(island_cobble_props(args.stone_normals));
    }
    // The movers' barrel, log and crate last (#79, #177), after the rocks.
    if args.movers > 0 {
        props.push(barrel_prop());
        props.extend(afloat::props());
    }
    // The walker's capsule and visor after them (#196).
    props.extend(character::player_props());
    props
}

/// The island's stones (#130), granite's then limestone's, eight each (the placement's most
/// per rock): the name, the shape and the half-size in metres. A rock is any of its rock's
/// eight alike, so a shape's count among them is its share: the granite mostly corestones,
/// a slab now and then, a tor in eight; the limestone mostly blocks, and flags.
const ISLAND_STONES: [(&str, StoneShape, [f32; 3]); 16] = [
    (
        "granite-corestone-1",
        StoneShape::Corestone,
        [1.4, 1.0, 1.2],
    ),
    (
        "granite-corestone-2",
        StoneShape::Corestone,
        [1.8, 0.9, 1.1],
    ),
    (
        "granite-corestone-3",
        StoneShape::Corestone,
        [1.0, 0.95, 1.0],
    ),
    (
        "granite-corestone-4",
        StoneShape::Corestone,
        [1.5, 1.2, 1.4],
    ),
    (
        "granite-corestone-5",
        StoneShape::Corestone,
        [1.2, 0.7, 0.9],
    ),
    ("granite-slab-1", StoneShape::Slab, [2.0, 0.45, 1.5]),
    ("granite-slab-2", StoneShape::Slab, [1.5, 0.35, 1.3]),
    ("granite-tor", StoneShape::Tor, [2.0, 1.2, 1.7]),
    ("limestone-block-1", StoneShape::Block, [1.2, 0.8, 1.0]),
    ("limestone-block-2", StoneShape::Block, [1.6, 0.6, 1.1]),
    ("limestone-block-3", StoneShape::Block, [0.9, 0.9, 0.8]),
    ("limestone-block-4", StoneShape::Block, [1.4, 1.1, 1.3]),
    ("limestone-block-5", StoneShape::Block, [1.0, 0.5, 0.7]),
    ("limestone-block-6", StoneShape::Block, [1.7, 1.0, 1.2]),
    ("limestone-flag-1", StoneShape::Block, [1.5, 0.25, 1.2]),
    ("limestone-flag-2", StoneShape::Block, [1.1, 0.2, 0.9]),
];

/// How many of [`ISLAND_STONES`] are granite (the first ones).
const GRANITE_STONES: usize = 8;

/// The stones in the island's rivers (#132, #133), granite's then limestone's: the name, the shape
/// and the half-size, a metre long. Mostly chunks the water broke off, of any proportions, their
/// edges worn round; a round pebble among them.
const ISLAND_COBBLES: [(&str, StoneShape, [f32; 3]); 10] = [
    ("granite-worn-1", StoneShape::Worn, [1.0, 0.7, 0.8]),
    ("granite-worn-2", StoneShape::Worn, [1.0, 0.5, 0.7]),
    ("granite-worn-3", StoneShape::Worn, [1.0, 0.8, 0.9]),
    ("granite-worn-4", StoneShape::Worn, [1.0, 0.45, 0.55]),
    ("granite-worn-5", StoneShape::Worn, [1.0, 0.65, 0.6]),
    ("granite-pebble", StoneShape::Cobble, [1.0, 0.75, 0.85]),
    ("limestone-worn-1", StoneShape::Worn, [1.0, 0.55, 0.8]),
    ("limestone-worn-2", StoneShape::Worn, [1.0, 0.7, 0.65]),
    ("limestone-worn-3", StoneShape::Worn, [1.0, 0.4, 0.75]),
    ("limestone-pebble", StoneShape::Cobble, [1.0, 0.75, 0.8]),
];

/// How many of [`ISLAND_COBBLES`] are granite (the first ones).
const GRANITE_COBBLES: usize = 6;

/// The props of [`ISLAND_COBBLES`], a metre long.
fn island_cobble_props(normals: f32) -> Vec<PropSpec> {
    ISLAND_COBBLES
        .iter()
        .enumerate()
        .map(|(i, &(name, shape, size))| PropSpec {
            name: name.to_owned(),
            kind: PropKind::Stone(Stone {
                seed: 150 + i as u64,
                shape,
                size,
                segments: 64,
                normal_weight: normals,
            }),
        })
        .collect()
}

/// The island's rocks from its rock sites (#130), unless `--instances` says otherwise.
const ISLAND_ROCKS: u32 = 60_000;

/// The props of [`ISLAND_STONES`].
fn island_stone_props(normals: f32) -> Vec<PropSpec> {
    ISLAND_STONES
        .iter()
        .enumerate()
        .map(|(i, &(name, shape, size))| PropSpec {
            name: name.to_owned(),
            kind: PropKind::Stone(Stone {
                seed: 130 + i as u64,
                shape,
                size,
                segments: if shape == StoneShape::Block { 96 } else { 80 },
                normal_weight: normals * size.iter().copied().fold(0.0, f32::max),
            }),
        })
        .collect()
}

/// A metal drum, 0.6 m across and 0.88 m long with two rolling hoops: the movers of `--movers`
/// (#79). Its axis is the lathe's, +y from its bottom's centre.
pub fn barrel_prop() -> PropSpec {
    let r = BARREL_RADIUS;
    PropSpec {
        name: "barrel".to_owned(),
        kind: PropKind::Lathe(Lathe {
            profile: vec![
                (0.0, 0.0),
                (r - 0.02, 0.0),
                (r, 0.02),
                (r, 0.28),
                (r + 0.012, 0.3),
                (r, 0.32),
                (r, 0.56),
                (r + 0.012, 0.58),
                (r, 0.6),
                (r, BARREL_LENGTH - 0.02),
                (r - 0.02, BARREL_LENGTH),
                (0.0, BARREL_LENGTH),
            ],
            around: 96,
            along: 64,
            flutes: 0,
            flute_depth: 0.0,
            flute_span: (0.0, 0.0),
        }),
    }
}

/// The barrel's radius and length, metres.
pub const BARREL_RADIUS: f32 = 0.3;
/// The barrel's length, metres.
pub const BARREL_LENGTH: f32 = 0.88;
/// The air near the water, a share of the sea's wind at 10 m: the spray drifts in it.
const SPRAY_WIND: f32 = 0.15;

/// The sea's stand-in until the water pass (D-038, #96): one opaque plane at 0 m, 262 km
/// across, over the island's sea floor and out to the horizon, on the sea's row. The coast is
/// where it meets the ground.
fn sea_prop() -> PropSpec {
    const SAMPLES: u32 = 33;
    PropSpec {
        name: "sea".to_owned(),
        kind: PropKind::Heightfield(Heightfield {
            key: "a flat sea at 0 m".to_owned(),
            samples: SAMPLES,
            spacing: 8192.0,
            source: Arc::new(|| Arc::new(vec![0.0; (SAMPLES * SAMPLES) as usize])),
            detail: None,
            window: None,
        }),
    }
}

/// The island (`docs/demos/island.md`): its heightfield cooked (or loaded) as the one
/// instance of the scene, on the ground's layered material with rock where the ground is
/// steep or high and grass elsewhere.
fn build_island(
    ctx: &Setup,
    args: &Args,
    cooked: Cooked,
    camera: &FlyCamera,
) -> Result<(MeshletScene, island_sand::SandWindow)> {
    let start = Instant::now();
    let props = island_props(args);
    let streamed = args.stream_pool > 0;
    let (meshes, cook_ms) = (cooked.meshes, cooked.ms);
    let mut builder = MeshletSceneBuilder::new();
    let ids: Vec<_> = meshes.iter().map(|m| builder.add_mesh(m)).collect();
    // The layers from the field: a texel every 4 m over the 16 km (stage 6's first rule), and
    // the rock sites, painted on the CPU: on the loading thread first (#201).
    let height = island_heights();
    let extent = height.extent() as f32;
    let texels = world().layers.texels;
    let IslandWater {
        ribbons,
        channels,
        lakes: lake_waters,
    } = island_water(&height);
    let painted = island_layers(args.water());
    let layers = painted.layers.clone();
    let sites = &painted.sites;
    builder.set_ray_traced(!args.no_shadows);
    builder.set_opacity_micromaps(args.omm);
    // The ground's tiles, then the sea, then the rocks (`island_props`).
    let tiles = (ISLAND_TILES * ISLAND_TILES) as usize;
    let (tile_ids, sea) = (&ids[..tiles], ids[tiles]);
    // The tiles cut for the rays as the one mesh they were (#106).
    builder.set_ray_group(tile_ids, forge_render::raytrace::TERRAIN_BUDGET);
    let mut materials = CityMaterials::new(&ctx.device)?;
    materials.island_ground(
        &layers.data,
        texels,
        extent,
        !world().layers.geology.is_none(),
        !world().layers.rock_sites.is_none(),
    )?;
    // The beach's sand round the walker (#197): a ground window the tiles leave to it, a mesh
    // of a vertex per point of its layer, raised by the ground and the layer and shaded by the
    // ground's own row where it stands.
    let ground_row = materials.of(&props[0].name);
    let window_mesh = builder.add_displaced_mesh(
        island_sand::SandWindow::cooked_mesh(),
        island_sand::SandWindow::height_field(),
    );
    builder.set_mesh_material(window_mesh, ground_row);
    builder.set_ground_window_mesh(window_mesh);
    for &tile in tile_ids {
        builder.set_windowed_ground(tile);
    }
    materials.apply(&mut builder, &props, &ids);
    let mut layout = CityLayout::island(args.instances.unwrap_or(if sites.is_some() {
        ISLAND_ROCKS
    } else {
        300_000
    }));
    if let Some((_, stats, _)) = &sites {
        layout.rocks = placement::RockRule::Sites {
            second: stats.limestone_share() as f32,
        };
    }
    layout.origin = scene_origin(args);
    builder.set_origin(layout.origin);
    if streamed {
        set_start_view(&mut builder, ctx, args, layout.origin, camera);
    }
    // The ground first: should the cull's work list overflow (`--no-lod`), the instances last in
    // the table are the ones dropped.
    for &tile in tile_ids {
        builder.add_instance(tile, Mat4::IDENTITY);
    }
    // The stand-in sea, unless the water surface draws the sea (issue #105).
    if !args.water() {
        builder.add_instance(sea, Mat4::IDENTITY);
    }
    // The stones in the rivers (#105), scaled to each stone, standing on the bed: the island's
    // cobbles (#132), or with `--no-rock-sites` the city's boulders.
    let boulders: Vec<(MeshId, f32)> = props
        .iter()
        .zip(&ids)
        .filter_map(|(p, &id)| match p.kind {
            PropKind::Boulder { radius, .. } => Some((id, radius)),
            _ => None,
        })
        .collect();
    let cobble = |names: &[(&str, StoneShape, [f32; 3])]| -> Vec<MeshId> {
        names
            .iter()
            .map(|(name, _, _)| ids[props.iter().position(|p| p.name == *name).expect("cobble")])
            .collect()
    };
    let cobbles = (!world().layers.rock_sites.is_none()).then(|| {
        (
            cobble(&ISLAND_COBBLES[..GRANITE_COBBLES]),
            cobble(&ISLAND_COBBLES[GRANITE_COBBLES..]),
        )
    });
    let geology = forge_procgen::GeologyRule::default();
    let mut stones = island_stones(&height, &ribbons, &channels);
    // And beside the steeper rivers' water, on their gravel (#118), clear of the water.
    let banked = island_bank_stones(&height, &ribbons, &channels);
    stones.extend_from_slice(&banked);
    // On the scree at the foot of their walls, the rubble piles scaled down to broken rock: a
    // pile on a third of its texels, 0.2 to 0.4 of its size, sunk a little (with `--no-rock-sites`:
    // the rock sites put the island's own stones there, #130).
    // The ground as the tiles draw it (#106): finer than the field, its cubic.
    let drawn = island_drawn();
    let factor = drawn_factor(world());
    let drawn_at = |x: f64, y: f64| {
        if factor > 1 {
            drawn.height_at(x, y)
        } else {
            channels.height_at(&height, x, y)
        }
    };
    let rubble: Vec<(MeshId, Mat4)> = {
        let piles: Vec<MeshId> = props
            .iter()
            .zip(&ids)
            .filter_map(|(p, &id)| matches!(p.kind, PropKind::Rubble { .. }).then_some(id))
            .collect();
        let cell = f64::from(extent) / f64::from(texels);
        let half = f64::from(extent) * 0.5;
        layers
            .data
            .iter()
            .enumerate()
            .filter(|&(_, &layer)| layer == island_layer::SCREE && !piles.is_empty())
            .filter_map(|(i, _)| {
                let (x, y) = ((i as u32 % texels) as i32, (i as u32 / texels) as i32);
                let draw = |salt: u64| {
                    forge_core::hash::unit_f32(forge_core::hash::hash_cell2(
                        SCREE_RUBBLE ^ salt,
                        x,
                        y,
                    ))
                };
                (draw(0) < 1.0 / 3.0).then(|| {
                    let at = [
                        (f64::from(x) + draw(1) as f64) * cell,
                        (f64::from(y) + draw(2) as f64) * cell,
                    ];
                    let ground = drawn_at(at[0], at[1]) as f32;
                    let mesh = piles[(draw(3) * piles.len() as f32) as usize % piles.len()];
                    (
                        mesh,
                        Mat4::from_scale_rotation_translation(
                            Vec3::splat(0.2 + 0.2 * draw(4)),
                            Quat::from_rotation_y(draw(5) * std::f32::consts::TAU),
                            Vec3::new((at[0] - half) as f32, ground - 0.1, (at[1] - half) as f32),
                        ),
                    )
                })
            })
            .collect()
    };
    for (mesh, transform) in &rubble {
        builder.add_instance(*mesh, *transform);
    }
    tracing::info!(
        bank_stones = banked.len(),
        rubble_on_scree = rubble.len(),
        "the steep valleys' stones and rubble"
    );
    let half = 0.5 * extent;
    for stone in &stones {
        // A cobble of the rock it lies on; on the limestone, half of them the granite the river
        // carried down from the hills.
        let (mesh, radius) = match &cobbles {
            Some((granite, limestone)) => {
                let [x, y] = stone.position;
                let on_limestone = geology.is_limestone(x, y, height.sample(x, y));
                let rock = if on_limestone && (stone.pick >> 16) & 1 == 1 {
                    limestone
                } else {
                    granite
                };
                (rock[stone.pick as usize % rock.len()], 1.0)
            }
            None => boulders[stone.pick as usize % boulders.len()],
        };
        builder.add_instance(
            mesh,
            Mat4::from_scale_rotation_translation(
                Vec3::splat(stone.radius as f32 / radius),
                Quat::from_rotation_y(stone.turn as f32 * std::f32::consts::TAU),
                Vec3::new(
                    stone.position[0] as f32 - half,
                    stone.bed as f32,
                    stone.position[1] as f32 - half,
                ),
            ),
        );
    }
    // The rocks: the GPU placement over the island's own heights, from its rock sites, the
    // granite's stones and the limestone's (`placement::RockRule::Sites`, #130); or with
    // `--no-rock-sites`, the city's boulders and rubble over its land (`RockRule::Land`). After
    // them, the movers' barrel (#79).
    let named = |names: &[(&str, StoneShape, [f32; 3])]| -> Vec<MeshId> {
        names
            .iter()
            .map(|(name, _, _)| ids[props.iter().position(|p| p.name == *name).expect("stone")])
            .collect()
    };
    let (rocks, second_rocks) = if sites.is_some() {
        (
            named(&ISLAND_STONES[..GRANITE_STONES]),
            named(&ISLAND_STONES[GRANITE_STONES..]),
        )
    } else {
        // The props after the tiles and the sea, less the movers' barrel, log and crate and the
        // walker's two.
        let movers_props = if args.movers > 0 { 3 } else { 0 };
        (
            ids[tiles + 1..ids.len() - ISLAND_WALKER_PROPS - movers_props].to_vec(),
            Vec::new(),
        )
    };
    let meshes = CityMeshes {
        buildings: Vec::new(),
        rocks: rocks.clone(),
        second_rocks,
        // No city: none of these is placed.
        lamp: rocks[0],
        fountain: rocks[0],
        column: rocks[0],
    };
    let first = builder.reserve_instances(&placement::mesh_counts(&layout, &meshes));
    // The movers (#79), the table's last instances: their transforms come every frame. The
    // barrels', then the walker's capsule and visor (#196).
    let mut movers = Vec::new();
    if args.movers > 0 {
        let [barrel, log, crate_] =
            [3, 2, 1].map(|from_end| ids[ids.len() - ISLAND_WALKER_PROPS - from_end]);
        let [barrels, logs, crates] = Barrels::movers(args.movers);
        movers.extend([(barrel, barrels), (log, logs), (crate_, crates)]);
    }
    movers.extend([2, 1].map(|from_end| (ids[ids.len() - from_end], 1)));
    // Then the sand window's (#197).
    movers.push((window_mesh, 1));
    builder.reserve_movers(&movers);
    // No rock on the cells the channels are carved in or the lakes' shores smoothed (the
    // placement reads the 8 m samples, which those cells no longer follow), nor under a lake:
    // their samples are set far under the rocks' 3 m.
    let mut rock_ground = height.data.clone();
    let side = height.size - 1;
    for &c in channels.refined() {
        let (i, j) = (c % side, c / side);
        for (di, dj) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            rock_ground[((j + dj) * height.size + i + di) as usize] = -1.0e6;
        }
    }
    for lake in &lake_waters {
        for j in lake.first[1]..lake.first[1] + lake.size[1] {
            for i in lake.first[0]..lake.first[0] + lake.size[0] {
                if lake.covers(i, j) {
                    rock_ground[(j * height.size + i) as usize] = -1.0e6;
                }
            }
        }
    }
    // The rock sites (#130) clear of those samples: a cell with any of them at its corners
    // takes no rock.
    let site_cells = sites.as_ref().map(|(map, stats, ms)| {
        let mut cells = map.data.clone();
        let per = map.spacing / height.spacing;
        let last = height.size - 1;
        for (c, cell) in cells.iter_mut().enumerate() {
            let (x, y) = (c as u32 % map.size, c as u32 / map.size);
            let span = |k: u32| {
                let lo = (f64::from(k) * per).floor() as u32;
                lo.min(last)..=((f64::from(k + 1) * per).ceil() as u32).min(last)
            };
            let clear = span(y)
                .all(|j| span(x).all(|i| rock_ground[(j * height.size + i) as usize] > -1.0e5));
            if !clear {
                *cell = 0;
            }
        }
        let placed = layout.counts().rocks as f64;
        let total: f64 = stats.by_site.iter().sum();
        let by_site: Vec<String> = forge_procgen::SITE_NAMES
            .iter()
            .zip(stats.by_site)
            .map(|(name, w)| format!("{name} {:.0}", placed * w / total.max(1.0)))
            .collect();
        tracing::info!(
            rocks = layout.counts().rocks,
            granite = layout.first_rocks(),
            limestone = layout.counts().rocks - layout.first_rocks(),
            by_site = %by_site.join(", "),
            cells = cells.iter().filter(|&&c| c & 0x7f > 0).count(),
            ms,
            "the island's rock sites (#130, --no-rock-sites)"
        );
        (cells, map.size, map.spacing as f32)
    });
    // Drawn finer, the rocks stand on the drawn samples, those nearest a sample set aside above
    // set aside too (#106).
    let (rock_ground, rock_samples, rock_spacing) = if factor > 1 {
        let (n, coarse, f) = (drawn.size, height.size, factor);
        let fine: Vec<f32> = (0..n * n)
            .map(|s| {
                let (i, j) = (s % n, s / n);
                let nearest = ((j + f / 2) / f) * coarse + (i + f / 2) / f;
                if rock_ground[nearest as usize] < -1.0e5 {
                    -1.0e6
                } else {
                    drawn.heights[s as usize]
                }
            })
            .collect();
        (fine, n, drawn.spacing)
    } else {
        (rock_ground, height.size, height.spacing)
    };
    let ground = Ground {
        heights: &rock_ground,
        samples: rock_samples,
        spacing: rock_spacing as f32,
        sites: site_cells
            .as_ref()
            .map(|(cells, size, spacing)| placement::RockSites {
                cells,
                size: *size,
                spacing: *spacing,
            }),
    };
    let residency = if streamed {
        // A scripted run streams its pages in the same frames each time (#439).
        Residency::Streamed(
            StreamingConfig::from_mib(args.stream_pool, args.stream_upload)
                .waiting_for_reads(args.fixed_step),
        )
    } else {
        Residency::All
    };
    let mut scene = builder.build_with(&ctx.device, residency)?;
    tracing::info!(
        pages = scene.page_count,
        mib = (u64::from(scene.page_count) * forge_geom::PAGE_SIZE as u64) >> 20,
        streamed,
        "cluster pages"
    );
    let report = placement::place(
        &ctx.device,
        &ctx.shaders,
        &scene,
        first,
        &layout,
        &meshes,
        &ground,
    )?;
    tracing::info!(
        rocks = report.placed,
        ms = %format_args!("{:.1}", report.ms),
        checksum = %format_args!("{:016x}", report.checksum),
        matches_cpu_mirror = report.matches_mirror,
        "island rocks placed"
    );
    // The instance culls read the sorted table by cells of 64 (issue #38).
    scene.build_cells(&ctx.device, &ctx.shaders)?;
    // The sun's shadows and the probes trace against the island and its rocks (#45, #53).
    scene.build_tlas(&ctx.device, &ctx.shaders)?;
    // The start view's pages, now the rocks are placed (#121).
    scene.load_start_view(&ctx.device)?;
    log_rays(&scene);
    tracing::info!(
        origin_m = args.origin,
        f32_spacing_m = forge_render::precision::ulp(args.origin.abs() + 0.5 * extent),
        "the scene's offset from the world's origin"
    );
    tracing::info!(
        triangles = scene.total_triangles,
        clusters = scene.instance_meshlets(),
        cook_ms = %format_args!("{cook_ms:.0}"),
        wall_ms = start.elapsed().as_millis(),
        "island ready"
    );
    let sand = island_sand::SandWindow::new(island_drawn(), Arc::new(layers));
    Ok((scene, sand))
}

/// The city: the terrain and the twenty props cooked (or loaded), the terrain placed once
/// at the origin and `args.instances` props placed over it by the GPU.
fn build_city(
    ctx: &Setup,
    args: &Args,
    cooked: Cooked,
    camera: &FlyCamera,
) -> Result<MeshletScene> {
    let start = Instant::now();
    let terrain = Terrain::city();
    let mut props = city_props();
    props.push(PropSpec {
        name: "terrain".to_owned(),
        kind: PropKind::Terrain(terrain.clone()),
    });
    let streamed = args.stream_pool > 0;
    let (meshes, cook_ms) = (cooked.meshes, cooked.ms);
    let mut builder = MeshletSceneBuilder::new();
    let ids: Vec<_> = meshes.iter().map(|m| builder.add_mesh(m)).collect();
    let mut layout = CityLayout::city(args.instances.unwrap_or(1_000_000));
    // The city stands `--origin` from the world's origin (issue #93): the scene's origin, an
    // integer cell and an offset, from which each instance gets its own cell; the layout stays
    // around its own centre.
    layout.origin = scene_origin(args);
    builder.set_origin(layout.origin);
    if streamed {
        set_start_view(&mut builder, ctx, args, layout.origin, camera);
    }
    // The heightfield the terrain mesh was sampled from.
    let heights_start = std::time::Instant::now();
    let heights = parallel_heights(&terrain);
    tracing::info!(
        samples = heights.len(),
        ms = heights_start.elapsed().as_millis(),
        "terrain heights"
    );
    let ground = Ground {
        heights: &heights,
        samples: terrain.samples(),
        spacing: terrain.spacing,
        sites: None,
    };
    // The ground's layers, a metre a texel: streets, sidewalks, plazas, lots, rock on the
    // steep hills (issue #42).
    let layers_start = std::time::Instant::now();
    let texels = terrain.size as u32;
    let layers = placement::ground_layers(&layout, &ground, texels);
    tracing::info!(
        texels,
        ms = layers_start.elapsed().as_millis(),
        "ground layers"
    );
    builder.set_ray_traced(!args.no_shadows);
    builder.set_opacity_micromaps(args.omm);
    let mut materials = CityMaterials::new(&ctx.device)?;
    materials.ground(&layers, texels, terrain.size)?;
    materials.apply(&mut builder, &props, &ids);
    let id = |name: &str| ids[props.iter().position(|p| p.name == name).expect("prop")];
    let terrain_id = id("terrain");
    builder.add_instance(terrain_id, Mat4::IDENTITY);
    let city = CityMeshes {
        buildings: props
            .iter()
            .zip(&ids)
            .filter(|(p, _)| matches!(p.kind, PropKind::Building(_)))
            .map(|(_, &id)| id)
            .collect(),
        rocks: props
            .iter()
            .zip(&ids)
            .filter(|(p, _)| matches!(p.kind, PropKind::Boulder { .. } | PropKind::Rubble { .. }))
            .map(|(_, &id)| id)
            .collect(),
        second_rocks: Vec::new(),
        lamp: id("lamp-post"),
        fountain: id("fountain"),
        column: id("column"),
    };
    let first = builder.reserve_instances(&placement::mesh_counts(&layout, &city));
    let residency = if streamed {
        // A scripted run streams its pages in the same frames each time (#439).
        Residency::Streamed(
            StreamingConfig::from_mib(args.stream_pool, args.stream_upload)
                .waiting_for_reads(args.fixed_step),
        )
    } else {
        Residency::All
    };
    let mut scene = builder.build_with(&ctx.device, residency)?;
    tracing::info!(
        pages = scene.page_count,
        mib = (u64::from(scene.page_count) * forge_geom::PAGE_SIZE as u64) >> 20,
        streamed,
        "cluster pages"
    );
    let report = placement::place(
        &ctx.device,
        &ctx.shaders,
        &scene,
        first,
        &layout,
        &city,
        &ground,
    )?;
    let counts = layout.counts();
    tracing::info!(
        placed = report.placed,
        buildings = counts.buildings,
        lamps = counts.lamps,
        plaza_props = counts.plaza_slots,
        rocks = counts.rocks,
        ms = %format_args!("{:.1}", report.ms),
        checksum = %format_args!("{:016x}", report.checksum),
        matches_cpu_mirror = report.matches_mirror,
        "instances placed"
    );
    if !report.matches_mirror {
        tracing::warn!("the placed meshes differ from the CPU mirror: the scene's counts are off");
    }
    // How finely an f32 resolves a position at the terrain's far edge (issue #93).
    tracing::info!(
        origin_m = args.origin,
        f32_spacing_m = forge_render::precision::ulp(args.origin.abs() + ground.half_size()),
        "the scene's offset from the world's origin"
    );
    // The instance culls read the sorted table by cells of 64 (issue #38).
    scene.build_cells(&ctx.device, &ctx.shaders)?;
    // The sun's shadows trace against every placed instance (issue #45).
    scene.build_tlas(&ctx.device, &ctx.shaders)?;
    // The start view's pages, now the instances are placed (#121).
    scene.load_start_view(&ctx.device)?;
    log_rays(&scene);
    tracing::info!(
        instances = scene.instance_count,
        triangles = scene.total_triangles,
        clusters = scene.instance_meshlets(),
        cook_ms = %format_args!("{cook_ms:.0}"),
        wall_ms = start.elapsed().as_millis(),
        "city ready"
    );
    Ok(scene)
}

/// Cooks (or loads) every prop of the city set in parallel and lays one of each out on a
/// grid, `SPACING` metres apart.
fn build_gallery(ctx: &Setup, args: &Args, cooked: Cooked) -> Result<(MeshletScene, Vec<Placed>)> {
    let start = Instant::now();
    let props = city_props();
    let (meshes, total_ms) = (cooked.meshes, cooked.ms);
    let mut builder = MeshletSceneBuilder::new();
    let mut placed = Vec::with_capacity(props.len());
    let ids: Vec<_> = meshes.iter().map(|m| builder.add_mesh(m)).collect();
    CityMaterials::new(&ctx.device)?.apply(&mut builder, &props, &ids);
    builder.set_ray_traced(!args.no_shadows);
    builder.set_opacity_micromaps(args.omm);
    builder.set_origin(scene_origin(args));
    for (i, (spec, mesh)) in props.iter().zip(&meshes).enumerate() {
        let id = ids[i];
        let (column, row) = (i as u32 % COLUMNS, i as u32 / COLUMNS);
        let position = Vec3::new(
            (column as f32 - (COLUMNS - 1) as f32 * 0.5) * SPACING,
            0.0,
            (row as f32 - 1.5) * SPACING,
        );
        builder.add_instance(id, Mat4::from_translation(position));
        placed.push(Placed {
            name: spec.name.clone(),
            center: position + Vec3::from(mesh.center),
            radius: mesh.radius,
        });
    }
    let mut scene = builder.build(&ctx.device)?;
    scene.build_tlas(&ctx.device, &ctx.shaders)?;
    tracing::info!(
        props = scene.instance_count,
        triangles = scene.total_triangles,
        clusters = scene.instance_meshlets(),
        prop_ms_sum = %format_args!("{total_ms:.0}"),
        wall_ms = start.elapsed().as_millis(),
        "gallery ready"
    );
    Ok((scene, placed))
}

/// Whether the run anti-aliases with DLAA where the device has it (D-070): every run, scripted
/// ones and their captures too, unless `--no-dlaa`, `--no-taa` or `--set r.aa=fsr|off`
/// ([`forge_app::SettingsArgs::wants_dlss`]).
fn wants_dlaa(args: &Args) -> bool {
    !args.no_dlaa && args.settings.wants_dlss(args.no_taa)
}

/// The `city-blocks` binary: the city, `--gallery` or `--island SEED`.
pub fn main_city() -> Result<()> {
    run(Args::parse(), "forge city-blocks", None)
}

/// The `island` binary (#96's step 3): the same demo with the island of `--island` (the world
/// file's seed unless given, #211) as its scene.
pub fn main_island() -> Result<()> {
    let matches = Args::command()
        .name("island")
        .about("The island: a 16 km island from a seed, its water, its rivers and its lakes")
        .get_matches();
    let mut args = Args::from_arg_matches(&matches)?;
    if args.island.is_none() {
        // The world file's island (#211).
        args.island = Some(
            world::IslandWorld::load(&world::path(&args))?
                .island
                .seed
                .value(),
        );
    }
    run(args, "forge island", None)
}

/// Runs the shared app over `args`, its window titled `title`: the city, the gallery or the
/// island, or `scenario`, a demo's own scene (`physics-lab`'s, #216).
pub fn run(args: Args, title: &'static str, scenario: Option<Box<dyn Scenario>>) -> Result<()> {
    run_making(args, title, move || scenario)
}

/// [`run`], its scenario made by `make` on the loading thread: the window and its loading screen
/// show while it is made, beside a fresh cache's shaders compiled ahead (#274: the city's plan
/// took 4 s before its window opened).
pub fn run_making(
    args: Args,
    title: &'static str,
    make: impl FnOnce() -> Option<Box<dyn Scenario>> + Send + 'static,
) -> Result<()> {
    // The island's world (#211, D-053): its file, then the flags over it.
    let path = world::path(&args);
    let mut described = world::IslandWorld::load(&path)?;
    let overrides = world::apply_flags(&mut described, &args);
    if args.print_world {
        print!("{}", described.to_toml()?);
        return Ok(());
    }
    world::set(described);
    TEXTURES
        .set(args.textures)
        .expect("the textures' mode, set once");
    POM_SETS
        .set(!args.no_pom_sets)
        .expect("the relief's sets, set once");
    if args.pom_sets {
        tracing::info!(
            "--pom-sets: the sets' relief is on by default now (--no-pom-sets to leave it out)"
        );
    }
    // The generated textures kept between starts, with the worlds' products (#274).
    forge_render::textures::keep_in(forge_core::derived::DerivedCache::new(
        forge_core::derived::cache_dir(forge_core::derived::CacheKind::World),
    ));
    let config = AppConfig {
        title: title.into(),
        settings: args.settings.clone(),
        vsync: args.vsync,
        validate: args.validate,
        frame_limit: args.frames,
        capture: args.capture.clone().map(|p| (p, args.capture_frame)),
        capture_every: args.capture_every,
        overlay: if args.overlay { Some(true) } else { None },
        force_fallback: args.force_fallback,
        // The Vulkan loader through Streamline only where DLAA may run, in a `dlss` build.
        streamline: cfg!(feature = "dlss") && wants_dlaa(&args),
        hdr: args.hdr,
        hdr_stops: args.hdr_stops,
        hdr_ui_white: args.hdr_ui_white,
        ssaa: args.ssaa,
        width: args.width,
        height: args.height,
        sound: !args.no_sound,
        sound_record: args.sound_record.clone(),
        // A scripted run's sound keeps the scene's time, not the wall clock's.
        sound_record_step: args.fixed_step.then_some(1.0 / args.step_hz),
        ..AppConfig::default()
    };
    // The props cook (or load from the cache) behind the loading screen (issue #25).
    forge_app::run_loading(config, move || {
        let mut scenario = make();
        if let Some(scenario) = scenario.as_mut() {
            scenario.prepare();
        }
        let cooked = cook(&args, scenario.as_deref());
        if args.island.is_some() {
            tracing::info!(file = %path.display(), ?overrides, "the island's world");
            forge_terrain::warm_island(args.water(), || {
                island_sand::SandWindow::cooked_mesh();
            });
        }
        let finish: Finish<Gallery> =
            Box::new(move |ctx| Gallery::new(ctx, args, cooked, title, scenario));
        Ok(finish)
    })
}

/// The acceleration structures' size, build time and how far their cuts may stand off the
/// drawn surfaces (issue #45).
/// Adds kind `name`'s line to `dir/bands.csv` (D-120's step 1, #449), the header first where the
/// file is new: its covered share, then for a frame alone, a triangle of the layout and a frame
/// with its neighbours, at each atlas level, the shares of the square that the pixels need and
/// that their box, 8 rows, 4 rows and convex hull would draw, and the worst view's 8 rows
/// (`forge_render::impostor::bands`).
fn write_band_shares(
    dir: &std::path::Path,
    name: &str,
    shares: &forge_render::impostor::bands::BandShares,
) -> std::io::Result<()> {
    use std::io::Write;
    let path = dir.join("bands.csv");
    let sets = [
        ("frame", &shares.own),
        ("triangle", &shares.triangle),
        ("around", &shares.around),
    ];
    let mut line = String::new();
    if !path.exists() {
        line.push_str("kind,covered");
        for (set, levels) in sets {
            for level in 0..levels.len() {
                for shape in ["kept", "box", "rows8", "rows4", "hull", "rows8_worst"] {
                    line.push_str(&format!(",{set}{level}_{shape}"));
                }
            }
        }
        line.push('\n');
    }
    line.push_str(&format!("{name},{:.4}", shares.covered));
    for (_, levels) in sets {
        for l in levels {
            for share in [l.kept, l.tight_box, l.rows8, l.rows4, l.hull, l.rows8_worst] {
                line.push_str(&format!(",{share:.4}"));
            }
        }
    }
    line.push('\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

fn log_rays(scene: &MeshletScene) {
    if let Some(rays) = scene.rays() {
        tracing::info!(
            blas_triangles = rays.triangles,
            max_cut_error = %format_args!("{:.3}", rays.max_cut_error),
            mib = rays.bytes() >> 20,
            hit_data_mib = rays.hit_bytes >> 20,
            blas_ms = %format_args!("{:.0}", rays.blas_ms),
            tlas_ms = %format_args!("{:.0}", rays.tlas_ms),
            "acceleration structures"
        );
    }
}

/// The scene's origin (`--origin`, issue #93): the same distance along every axis, split into
/// an integer cell and an offset from an `f64`, so the split is exact.
pub fn scene_origin(args: &Args) -> forge_render::CellPos {
    forge_render::CellPos::from_f64(glam::DVec3::splat(f64::from(args.origin)))
}

/// [`Terrain::heights`] on the job system, 64 rows to a job.
fn parallel_heights(terrain: &Terrain) -> Vec<f32> {
    let n = terrain.samples() as usize;
    let mut heights = vec![0.0; n * n];
    TaskPool::client().scope(|s| {
        for (chunk, rows) in heights.chunks_mut(64 * n).enumerate() {
            s.spawn(move |_| terrain.heights_into((chunk * 64) as u32, rows));
        }
    });
    heights
}

/// NRD's library folder: `FORGE_NRD_DIR`, else the workspace's `nrd-sdk/bin` (D-049).
fn nrd_dir() -> std::path::PathBuf {
    std::env::var_os("FORGE_NRD_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            forge_app::workspace_root_from(env!("CARGO_MANIFEST_DIR")).join("nrd-sdk/bin")
        })
}

/// The most metres the probes' finest cascade stands ahead along the view (`r.gi.probe_ahead`,
/// D-088): 20 gained most at the Bistro's Exterior_1, nearly what probes a metre apart everywhere
/// gave, at no cost.
const PROBE_AHEAD: f32 = 20.0;
/// The least change of the view's reach that moves the cascade's place, metres (`probe_focus`).
const PROBE_FOCUS_STEP: f32 = 2.0;
/// How far the occlusion reaches under D-088's bounce, metres (`r.ao.contact`): the contacts
/// REBLUR blurs, a stair's steps, the bounce's rays seeing the rest. Of 0.3, 0.45, 0.6 and 1.5 m,
/// 0.6 brought the Bistro in clay and the village's room nearest the path; 1.5 darkened Exterior_1
/// twice, GTAO over the rays' own occlusion.
const AO_CONTACT: f32 = 0.6;
/// The occlusion's thin occluder compensation (`r.ao.thin`, XeGTAO's) where it reaches
/// `r.ao.radius` (no traced bounce): none. The owner, walking past the village's balconies, saw
/// the wall "too dark between the bars", a patch that moved with the camera (#442): the bars
/// stand 0.8 m before their wall, inside the 1.5 m reach, and the horizon takes each for solid
/// down to the wall, 24 % darker between them than beside them. At 0.7 (XeGTAO's most) 11 % is
/// left and at 1.5 5 %, but every view of the village changes in 9 to 25 % of its pixels and the
/// halls' corners go flat: the setting stays for the A/B, off.
const AO_THIN: f32 = 0.0;

#[cfg(test)]
mod tests {
    use super::*;

    // D-089: the command line's compensation, else the look's by day, else the shared stop.
    #[test]
    fn the_flag_wins_then_the_look_by_day_then_the_shared_stop() {
        assert_eq!(
            metered_compensation(None, None, false),
            EXPOSURE_COMPENSATION
        );
        assert_eq!(metered_compensation(None, Some(1.5), false), 1.5);
        assert_eq!(
            metered_compensation(None, Some(1.5), true),
            EXPOSURE_COMPENSATION
        );
        assert_eq!(metered_compensation(Some(1.0), Some(1.5), false), 1.0);
        assert_eq!(metered_compensation(Some(-0.5), None, true), -0.5);
    }
}
