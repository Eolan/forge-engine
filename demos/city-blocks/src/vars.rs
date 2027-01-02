//! The gallery's settings (D-069): the renderer's shared ones (`forge_render::settings`), each
//! registered with the default every demo shares and set to what the flags made of it, applied
//! to the gallery when they change, set from the console (no key sets them since D-069's key
//! map). The city, the island, the physics lab and the city plan are galleries: one place for
//! all four.

use forge_app::Context;
use forge_app::settings::{Settings, Source, Spec, Var};
use forge_render::CullFlags;
use forge_render::exposure::{LIT_NIGHT_FLOOR, NO_NIGHT_FLOOR};
use forge_render::settings::{self as rs, AA_DLAA, AA_DLSS, AA_FSR, AA_OFF};

use crate::Gallery;

/// The handles of the gallery's settings.
pub(crate) struct RenderVars {
    aa: Var<usize>,
    /// The upscalers' modes (#377): how much smaller DLSS and FSR render under `r.aa dlss` and
    /// `r.aa fsr`.
    dlss_mode: Var<usize>,
    fsr_mode: Var<usize>,
    fsr_sharpen: Var<bool>,
    fsr_sharpness: Var<f64>,
    fsr_velocity_factor: Var<f64>,
    /// The jitter's positions at the window's size (`r.aa.jitter`, #440).
    aa_jitter: Var<usize>,
    /// The cut-outs that grow fuller far off do (`r.cutouts.fuller`, D-116).
    fuller_cutouts: Var<bool>,
    tonemap: Var<usize>,
    bloom: Var<bool>,
    bloom_strength: Var<f64>,
    local: Var<usize>,
    ao: Var<bool>,
    ao_radius: Var<f64>,
    pom: Var<bool>,
    pom_steps: Var<i64>,
    pom_shadow_steps: Var<i64>,
    pom_fade: Var<f64>,
    pom_scale: Var<f64>,
    micro_ao: Var<f64>,
    micro_bump: Var<bool>,
    ao_material: Var<usize>,
    texture_lod_bias: Var<f64>,
    show_input: Var<i64>,
    show_probes: Var<i64>,
    gi_reference: Var<i64>,
    gi_trace: Var<bool>,
    gi_cache: Var<usize>,
    gi_probe_ahead: Var<f64>,
    ao_ignore_nearer: Var<f64>,
    ao_thin: Var<f64>,
    ao_thin_materials: Var<bool>,
    ao_contact: Var<f64>,
    exposure_brighten: Var<f64>,
    exposure_darken: Var<f64>,
    exposure_night_floor: Var<f64>,
    /// The player's brightness (#377), added to the scene's compensation.
    brightness: Var<f64>,
    exposure_shade_adapt: Var<f64>,
    probes: Var<bool>,
    sky_light: Var<bool>,
    sun_disc: Var<bool>,
    lod_error: Var<f64>,
    sw_raster: Var<usize>,
    wireframe: Var<bool>,
    /// The mirrors' motion vectors moved towards their reflections (`r.reflections.motion`).
    reflection_motion: Var<bool>,
    /// The decals' mirror rays (`r.reflections.decals`, #395).
    decal_reflections: Var<bool>,
    /// The sheers behind the clear panes (`r.glass.sheers`, D-080 step 2).
    glass_sheers: Var<bool>,
    /// The curtains drawn for the night (`r.glass.curtains`, D-080 step 2).
    glass_curtains: Var<bool>,
    /// Without probes, the street cubes in the panes' mirror (`r.glass.cubes`, #464).
    glass_cubes: Var<bool>,
    /// Rays meet fading instances by chance matching their drawn share (`r.rays.fade`, D-110).
    ray_fade: Var<bool>,
    /// The settings that are a bit of the culling flags: shadows, reflections, culling, LOD and
    /// the debug views.
    bits: Vec<(Var<bool>, u32)>,
    /// The sun's shadows' denoiser (`r.shadows.denoiser`, F6 before D-069), where there is one.
    denoiser: Option<Var<usize>>,
    /// Its frames of history (`r.shadows.history`, #337), where there is one.
    shadow_history: Option<Var<i64>>,
    /// The sun's shadow by rays or by the shadow rings (`r.shadows.mode`, D-108).
    shadow_mode: Var<usize>,
    /// The smooth rows' reflections by rays or from the screen (`r.reflections.mode`, D-108).
    reflection_mode: Var<usize>,
    /// The most steps a reflected ray takes over the screen.
    screen_steps: Var<i64>,
    /// How far behind a surface a reflected ray may be and meet it, metres.
    screen_thickness: Var<f64>,
    /// Whether a screen reflection's miss reads the cubes.
    reflection_cubes: Var<bool>,
    /// The faces of the cubes a frame may draw.
    cube_budget: Var<i64>,
    /// Whether, with no probes, a room's ambient comes from its cube.
    cube_ambient: Var<bool>,
    cube_portals: Var<bool>,
    cube_portals_by_light: Var<bool>,
    cube_sky: Var<bool>,
    /// The near light from the screen.
    screen_gi: Var<bool>,
    /// How far a surface lights another by it, metres.
    screen_gi_radius: Var<f64>,
    /// Its slices per pixel.
    screen_gi_slices: Var<i64>,
    /// With no probes, the open sky's light as the heights seen from above leave it (D-108 step 6).
    height_light: Var<bool>,
    /// How far a direction is marched against them, metres.
    height_reach: Var<f64>,
    /// What a blocked direction's face is taken to reflect.
    height_reflectance: Var<f64>,
    height_wall_reflectance: Var<f64>,
    height_ground_reflectance: Var<f64>,
    height_closed_density: Var<f64>,
    /// Directions a pixel marches each frame, and steps a direction takes.
    height_directions: Var<i64>,
    height_steps: Var<i64>,
    /// The street cubes' ambient light over it, else left out.
    height_street_cubes: Var<bool>,
    height_cube_colour: Var<bool>,
    height_cube_tint: Var<bool>,
    height_bounce_blue: Var<f64>,
    height_plants: Var<bool>,
    height_panes: Var<bool>,
    height_lamps: Var<bool>,
    height_crowns: Var<bool>,
    height_undersides: Var<bool>,
    height_walk: Var<bool>,
    height_spread: Var<bool>,
    /// The rings' filter and cost (`r.shadows.*`, D-108).
    ring_search_taps: Var<i64>,
    ring_filter_taps: Var<i64>,
    ring_radius: Var<f64>,
    ring_reach: Var<f64>,
    ring_bias: Var<f64>,
    ring_normal: Var<f64>,
    ring_contact: Var<bool>,
    ring_contact_steps: Var<i64>,
    ring_contact_reach: Var<f64>,
    ring_contact_thickness: Var<f64>,
    ring_contact_far: Var<f64>,
    ring_atlas: Var<bool>,
    ring_atlas_budget: Var<i64>,
    ring_atlas_movers: Var<i64>,
    ring_budget: Var<i64>,
    ring_lod: Var<f64>,
    /// The catalogue's stars and the Moon's albedo at night (`r.sky.real`, the period key
    /// before D-069), where the night has them.
    sky_real: Option<Var<bool>>,
    /// The tank's water view (`r.show.liquid`, 1 to 3 before D-069), where there is a tank.
    liquid: Option<Var<usize>>,
}

impl Gallery {
    /// Registers the gallery's settings, from the state its flags gave it.
    pub(crate) fn register_vars(&mut self, s: &mut Settings) {
        let ring_filter = self.renderer.ring_filter;
        // A night with lamps keyed on its lamps (D-080): its exposure no lower than EV100 +1
        // (`LIT_NIGHT_FLOOR`, the owner's choice of 2026-12-12; 0 from 2026-10-31), so a lit
        // window shows its room rather than white. Keyed on the moon (about EV100 -2), a window's
        // 25 cd/m² stood 12 stops over middle grey. A night without lamps (the island, a planet)
        // keeps the moonlit key.
        let time = self.sea_time as f32;
        let lit_night = !self.args.no_lamps
            && self
                .running
                .as_mut()
                .is_some_and(|r| !r.lamps(time).is_empty());
        let night_floor = if lit_night {
            LIT_NIGHT_FLOOR
        } else {
            NO_NIGHT_FLOOR
        };
        if self.auto_exposure.night_floor == NO_NIGHT_FLOOR {
            self.auto_exposure.night_floor = night_floor;
        }
        // DLAA where it runs, else FSR (D-070).
        let aa_default = if self.dlaa.is_some() { AA_DLAA } else { AA_FSR };
        let aa_now = if self.dlaa_on {
            AA_DLAA
        } else if self.fsr_on {
            AA_FSR
        } else {
            AA_OFF
        };
        let local_now = match (self.local_settings.enabled, self.local_settings.view) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        };
        let flags = self.flags;
        let bit = |b: u32| flags.has(b);
        let bits = [
            (rs::shadows(true), CullFlags::SHADOWS, true),
            (rs::sky_reflections(true), CullFlags::SKY_REFLECTIONS, true),
            (rs::ray_reflections(true), CullFlags::RAY_REFLECTIONS, true),
            (rs::single_scatter(false), CullFlags::SINGLE_SCATTER, false),
            (rs::occlusion(true), CullFlags::OCCLUSION, true),
            (rs::lod(true), CullFlags::LOD, true),
            (
                rs::show("meshlets", "Each meshlet in a colour of its own."),
                CullFlags::MESHLET_COLORS,
                false,
            ),
            (
                rs::show("lod", "Each cluster coloured by its level of detail."),
                CullFlags::LOD_COLORS,
                false,
            ),
            (
                rs::show("raster", "The software rasteriser's pixels in green."),
                CullFlags::SHOW_RASTER,
                false,
            ),
            (
                rs::show("ao", "The ambient occlusion alone, as a grey surface."),
                CullFlags::SHOW_AO,
                false,
            ),
            (
                rs::show(
                    "gi",
                    "The light the sky and the probes send a white surface.",
                ),
                CullFlags::SHOW_GI,
                false,
            ),
            (
                rs::show("culled", "What occlusion or cone culling rejected, in red."),
                CullFlags::SHOW_CULLED,
                false,
            ),
            (
                rs::show(
                    "regions",
                    "Each surface tinted by the probe region lighting it (D-068).",
                ),
                CullFlags::SHOW_REGIONS,
                false,
            ),
            (
                rs::show(
                    "ladder",
                    "The meshes instances cross to on their ladders, in blue (D-075).",
                ),
                CullFlags::SHOW_LADDER,
                false,
            ),
        ]
        .into_iter()
        .map(|(spec, b, default)| (s.add_from(spec, default, bit(b)), b))
        .collect();
        // What only some galleries have: the shadows' denoisers, the real night sky, the tank.
        let denoiser = (!self.sun_shadows.is_empty()).then(|| {
            let now = match self.sun_shadow_on {
                Some(index) => {
                    let name = self.sun_shadows[index].kind().name();
                    DENOISERS
                        .iter()
                        .position(|d| d.eq_ignore_ascii_case(name))
                        .unwrap_or(0)
                }
                None => DENOISERS.len() - 1,
            };
            s.add_from(
                Spec::choice(
                    "r.shadows.denoiser",
                    DENOISERS,
                    0,
                    "The sun's soft shadows' denoiser: NVIDIA's SIGMA where NRD's library is, \
                     AMD's FidelityFX, or none (one ray a frame and the anti-aliasing's average).",
                ),
                0,
                now,
            )
        });
        let sky_real = self.night.as_ref().filter(|n| n.has_real()).map(|night| {
            s.add_from(
                Spec::bool(
                    "r.sky.real",
                    false,
                    "At night, the catalogue's stars and the Moon's albedo (D-046).",
                ),
                false,
                night.show_real,
            )
        });
        let liquid = self.liquid.is_some().then(|| {
            let now = match self.liquid_mode {
                forge_render::LiquidMode::Look => 0,
                forge_render::LiquidMode::Speed => 1,
                forge_render::LiquidMode::Landing => 2,
            };
            s.add_from(
                Spec::choice(
                    "r.show.liquid",
                    LIQUID_VIEWS,
                    0,
                    "The tank's water as it looks, coloured by its speed, or by where its rays \
                     land (#156).",
                ),
                0,
                now,
            )
        });
        // The scene's own curve (`Look::tonemap`) where the flag, the files and `--set` name
        // none: set as the program's, so the console says where it came from.
        let tonemap = s.add_from(
            rs::tonemap(Tonemap::AgXPunchy),
            rs::tonemap_index(Tonemap::AgXPunchy),
            rs::tonemap_index(self.tonemap),
        );
        if let Some(curve) = self.look_tonemap
            && s.source(tonemap) == Source::Default
        {
            s.set_by(tonemap, rs::tonemap_index(curve), Source::Code);
            self.tonemap = curve;
        }
        self.vars = Some(RenderVars {
            aa: s.add_from(rs::aa(aa_default), aa_default, aa_now),
            dlss_mode: s.add(rs::dlss_mode(DlssMode::Quality)),
            fsr_mode: s.add(rs::fsr_mode(FsrMode::NativeAa)),
            fsr_sharpen: s.add(rs::fsr_sharpen(rs::FSR_SHARPEN)),
            fsr_sharpness: s.add(rs::fsr_sharpness(rs::FSR_SHARPNESS)),
            fsr_velocity_factor: s.add(rs::fsr_velocity_factor(rs::FSR_VELOCITY_FACTOR)),
            aa_jitter: s.add(rs::aa_jitter()),
            fuller_cutouts: s.add(rs::fuller_cutouts()),
            tonemap,
            bloom: s.add_from(rs::bloom(true), true, self.bloom_on),
            // A look's own as the setting's default (`--set` and forge.cfg win over it), written as in decimal.
            bloom_strength: {
                let strength = self.taa.bloom_strength;
                let default = if self.bloom.highlights.is_some() {
                    strength.to_string().parse().unwrap_or(f64::from(strength))
                } else {
                    0.04
                };
                s.add_from_f32(rs::bloom_strength(default), default, strength)
            },
            local: s.add_from(rs::local_exposure(0), 0, local_now),
            ao: s.add_from(rs::ao(true), true, self.ao_on),
            ao_radius: s.add_from_f32(rs::ao_radius(1.5), 1.5, self.args.ao_radius),
            texture_lod_bias: s.add_from_f32(rs::texture_lod_bias(0.0), 0.0, self.texture_bias),
            show_input: s.add(rs::show_input(0)),
            show_probes: s.add(rs::show_probes(0)),
            gi_reference: s.add(rs::gi_reference(0)),
            gi_trace: s.add(rs::gi_trace(true)),
            gi_cache: s.add(rs::gi_cache(gi_cache_default(&self.args.settings))),
            gi_probe_ahead: s.add(rs::gi_probe_ahead(f64::from(crate::PROBE_AHEAD))),
            ao_ignore_nearer: s.add(rs::ao_ignore_nearer(0.0)),
            ao_thin: s.add(rs::ao_thin(f64::from(crate::AO_THIN))),
            ao_thin_materials: s.add(rs::ao_thin_materials(true)),
            ao_contact: s.add(rs::ao_contact(f64::from(crate::AO_CONTACT))),
            // The scene's own (its look's) as the settings' defaults, written as in decimal.
            exposure_brighten: {
                let speed = self.auto_exposure.speed_brighten;
                let default = speed.to_string().parse().unwrap_or(f64::from(speed));
                s.add_from_f32(rs::exposure_speed_brighten(default), default, speed)
            },
            exposure_darken: {
                let speed = self.auto_exposure.speed_darken;
                let default = speed.to_string().parse().unwrap_or(f64::from(speed));
                s.add_from_f32(rs::exposure_speed_darken(default), default, speed)
            },
            exposure_night_floor: s.add_from_f32(
                rs::exposure_night_floor(f64::from(night_floor)),
                f64::from(night_floor),
                self.auto_exposure.night_floor,
            ),
            brightness: s.add(rs::brightness()),
            // The scene's own (its look's, D-093) as the setting's default.
            exposure_shade_adapt: s.add_from_f32(
                rs::exposure_shade_adapt(f64::from(self.auto_exposure.shade_adapt)),
                f64::from(self.auto_exposure.shade_adapt),
                self.auto_exposure.shade_adapt,
            ),
            probes: s.add_from(rs::probes(true), true, self.probes_on),
            sky_light: s.add_from(rs::sky_light(true), true, self.sky_light),
            sun_disc: s.add_from(
                rs::sun_disc(true),
                true,
                self.renderer.sun_angular_radius > 0.0,
            ),
            lod_error: s.add_from_f32(rs::lod_error(1.0), 1.0, self.args.lod_error),
            sw_raster: s.add_from(
                rs::sw_raster(SwRaster::Auto),
                rs::sw_raster_index(SwRaster::Auto),
                rs::sw_raster_index(self.args.sw_raster),
            ),
            wireframe: s.add_from(
                rs::show("wireframe", "The triangles' edges over the frame."),
                false,
                self.wireframe,
            ),
            reflection_motion: s.add_from(
                rs::reflection_motion(true),
                true,
                self.reflection_motion,
            ),
            decal_reflections: s.add_from(
                rs::decal_reflections(true),
                true,
                self.renderer.decal_mirrors,
            ),
            glass_sheers: s.add(rs::glass_sheers(true)),
            glass_curtains: s.add(rs::glass_curtains(true)),
            glass_cubes: s.add(rs::glass_cubes(true)),
            ray_fade: s.add_from(rs::ray_fade(false), false, self.renderer.fade_rays),
            pom: s.add(rs::pom(self.renderer.relief.enabled)),
            pom_steps: s.add(rs::pom_steps(i64::from(self.renderer.relief.steps))),
            pom_shadow_steps: s.add(rs::pom_shadow_steps(i64::from(
                self.renderer.relief.shadow_steps,
            ))),
            pom_fade: s.add(rs::pom_fade(f64::from(self.renderer.relief.fade))),
            pom_scale: s.add(rs::pom_scale(f64::from(self.renderer.relief.scale))),
            micro_ao: s.add(rs::micro_ao(f64::from(self.renderer.relief.micro_ao))),
            micro_bump: s.add(rs::micro_bump(self.renderer.relief.micro_bump)),
            ao_material: s.add(rs::ao_material(usize::from(self.renderer.relief.ao_min))),
            bits,
            denoiser,
            shadow_history: (!self.sun_shadows.is_empty()).then(|| {
                let history = forge_render::sun_shadow::SHADOW_HISTORY as i64;
                s.add(rs::shadow_history(history))
            }),
            reflection_mode: s.add(Spec::choice(
                "r.reflections.mode",
                REFLECTION_MODES,
                usize::from(self.scene.rays().is_none()),
                "The smooth surfaces' reflections by rays, or from the screen (D-108), which needs none.",
            )),
            screen_steps: s.add(Spec::int(
                "r.reflections.screen_steps",
                i64::from(self.renderer.screen_steps),
                8..=256,
                "Screen reflections: the most steps a ray takes.",
            )),
            screen_thickness: s.add(Spec::float(
                "r.reflections.thickness",
                f64::from(self.renderer.screen_thickness),
                0.02..=8.0,
                "Screen reflections: how far behind a surface a ray may be and meet it, metres.",
            )),
            reflection_cubes: s.add(Spec::bool(
                "r.reflections.cubes",
                self.renderer.cubes_on,
                "Screen reflections: a miss reads the scene's reflection cubes, else the sky.",
            )),
            cube_budget: s.add(Spec::int(
                "r.reflections.cube_budget",
                self.renderer.cube_budget as i64,
                0..=6,
                "Reflection cubes: the faces a frame may draw.",
            )),
            screen_gi: s.add(Spec::bool(
                "r.gi.screen",
                self.scene.rays().is_none(),
                "Without rays, the near light from the screen over the ambient light (D-108).",
            )),
            screen_gi_radius: s.add(Spec::float(
                "r.gi.screen_radius",
                f64::from(self.screen_gi_settings.radius),
                0.25..=8.0,
                "Near light from the screen: how far a surface lights another, metres.",
            )),
            screen_gi_slices: s.add(Spec::int(
                "r.gi.screen_slices",
                i64::from(self.screen_gi_settings.slices),
                1..=4,
                "Near light from the screen: slices per pixel.",
            )),
            cube_ambient: s.add(Spec::bool(
                "r.gi.cube_ambient",
                self.renderer.cube_ambient,
                "With no probes, a room's ambient light from its reflection cube, else the sky's.",
            )),
            cube_portals: s.add(Spec::bool(
                "r.gi.portals",
                self.renderer.cube_portals,
                "With no probes, a room's daylight through its openings: what a window, a door or \
                 a doorway lets in lands on what stands by it, from the opening's rectangle, in \
                 place of the even light its cube sees from the room's middle (#417).",
            )),
            cube_portals_by_light: s.add(Spec::bool(
                "r.gi.portals_by_light",
                self.renderer.cube_portals_by_light,
                "With no probes, a room keeps eight of its openings and the four that bring the \
                 most light stand, measured at each round: by day the doors that lead outdoors, \
                 by night the lit rooms' doorways (#466). Off, its four largest, as before.",
            )),
            cube_sky: s.add(Spec::bool(
                "r.gi.portals_sky",
                self.renderer.cube_sky_mean,
                "Without rays, the sky an opening that leads outdoors lets in is held to the mean \
                 of the sky over the half-space it faces, not the part the room's middle looks at \
                 (the glow round a low sun, #460).",
            )),
            height_light: s.add(Spec::bool(
                "r.gi.heights",
                self.scene.rays().is_none(),
                "Without rays, the open sky's light as the buildings round a surface leave it: \
                 directions marched against the heights seen from above (D-108 step 6).",
            )),
            height_reach: s.add(Spec::float(
                "r.gi.heights_reach",
                f64::from(self.renderer.height_settings.reach),
                8.0..=1024.0,
                "Light from the heights: how far a direction is marched, metres.",
            )),
            height_reflectance: s.add(Spec::float(
                "r.gi.heights_reflectance",
                f64::from(self.renderer.height_settings.reflectance),
                0.0..=1.0,
                "Light from the heights: what a blocked direction's face is taken to reflect.",
            )),
            height_wall_reflectance: s.add(Spec::float(
                "r.gi.heights_wall_reflectance",
                f64::from(self.renderer.height_settings.wall_reflectance),
                0.0..=1.0,
                "Light from the heights: what a wall a blocked direction met reflects of the \
                 sun's light (#474); the sky's light on any face keeps r.gi.heights_reflectance.",
            )),
            height_ground_reflectance: s.add(Spec::float(
                "r.gi.heights_ground_reflectance",
                f64::from(self.renderer.height_settings.ground_reflectance),
                0.0..=1.0,
                "Light from the heights: what the ground and the roofs a blocked direction met \
                 reflect of the sun's light (D-126); the sky's light on them keeps \
                 r.gi.heights_reflectance.",
            )),
            height_closed_density: s.add(Spec::float(
                "r.gi.heights_closed_density",
                f64::from(self.renderer.height_settings.closed_density),
                0.0..=8.0,
                "Light from the heights: what a crown met from outside stops of the light \
                 through it, per metre (#474).",
            )),
            height_directions: s.add(Spec::int(
                "r.gi.heights_directions",
                i64::from(self.renderer.height_settings.directions),
                1..=32,
                "Light from the heights: directions a pixel marches each frame.",
            )),
            height_steps: s.add(Spec::int(
                "r.gi.heights_steps",
                i64::from(self.renderer.height_settings.steps),
                4..=48,
                "Light from the heights: steps a direction takes out to its reach.",
            )),
            height_cube_colour: s.add(Spec::bool(
                "r.gi.heights_cube_colour",
                self.renderer.height_settings.cube_colour,
                "Light from the heights: its amount kept, its colour the street cubes' where one \
                 stands (what the shade faces, the sunlit paving and the lawn), not the grey of \
                 a blocked direction's guessed reflectance (#420).",
            )),
            height_cube_tint: s.add(Spec::bool(
                "r.gi.heights_cube_tint",
                self.renderer.height_settings.cube_tint,
                "Light from the heights, with r.gi.heights_cube_colour: the street cubes' colour                  laid on it. Off where the look gives the bounce a colour (#480): a cube stands                  where the camera has been, and a white front reached across a lawn stood green.",
            )),
            height_bounce_blue: s.add(Spec::float(
                "r.gi.heights_bounce_blue",
                f64::from(self.renderer.height_settings.bounce_blue),
                0.2..=1.5,
                "Light from the heights: the blue of what a blocked direction sends back,                  against a grey's of the same luminance (#480); 1, grey.",
            )),
            height_panes: s.add(Spec::bool(
                "r.gi.heights_panes",
                self.renderer.height_settings.panes,
                "Light from the heights: the cloths behind a window's glass take it, gathered at \
                 each pane, as the wall round them does (#465). Off, the open sky's whole amount.",
            )),
            height_plants: s.add(Spec::bool(
                "r.gi.heights_plants",
                self.renderer.height_settings.plants,
                "Light from the heights: a plant's own leaves and bark take it, read as their \
                 crown's (#462). Off, they take the open sky's whole amount, and the leaves and \
                 trunk under a crown are six times a path's.",
            )),
            height_lamps: s.add(Spec::bool(
                "r.gi.heights_lamps",
                self.renderer.height_settings.lamps,
                "Light from the heights: what a direction meets is lit by the street's lamps \
                 too and sends that light back, most of the lamps' first bounce by night \
                 (D-122). Off, a wall no lamp lights keeps the night sky's light alone.",
            )),
            height_crowns: s.add(Spec::bool(
                "r.gi.heights_crowns",
                self.renderer.height_settings.crowns,
                "Light from the heights: a direction goes through a plant's crown as through \
                 something half open, and takes the crown's light for what it stops (#418). Off, \
                 the lawn under a tree has the whole sky.",
            )),
            height_undersides: s.add(Spec::bool(
                "r.gi.heights_undersides",
                self.renderer.height_settings.undersides,
                "Light from the heights: what stands outside a plant's crown meets it as it is \
                 drawn, between its top and its underside, its holes filled, and dark for what \
                 it stops (D-123). Off, every direction takes the crowns as #418 guessed them.",
            )),
            height_walk: s.add(Spec::bool(
                "r.gi.heights_walk",
                self.renderer.height_settings.walk,
                "Light from the heights: a direction from outside every crown walks down \
                 pyramids of highest points and cannot miss what stands in its way (D-124). \
                 Off, it takes r.gi.heights_steps.",
            )),
            height_spread: s.add(Spec::bool(
                "r.gi.heights_spread",
                self.renderer.height_settings.spread,
                "Light from the heights: a direction ends where it stands over everything, and \
                 the steps that saves go to the low directions (D-123). Off, every direction \
                 takes r.gi.heights_steps.",
            )),
            height_street_cubes: s.add(Spec::bool(
                "r.gi.heights_street_cubes",
                self.renderer.height_settings.street_cubes,
                "Light from the heights: the street cubes' ambient light stays over it where they \
                 stand, else only a room's cube does.",
            )),
            shadow_mode: s.add(Spec::choice(
                "r.shadows.mode",
                SHADOW_MODES,
                usize::from(self.scene.rays().is_none()),
                "The sun's shadow by rays, or by the cached shadow rings (D-108), which need none.",
            )),
            ring_search_taps: s.add(Spec::int(
                "r.shadows.search_taps",
                i64::from(ring_filter.search_taps),
                1..=64,
                "Shadow rings: taps of the blocker search.",
            )),
            ring_filter_taps: s.add(Spec::int(
                "r.shadows.filter_taps",
                i64::from(ring_filter.filter_taps),
                1..=64,
                "Shadow rings: taps of the filter.",
            )),
            ring_radius: s.add(Spec::float(
                "r.shadows.max_radius",
                f64::from(ring_filter.max_radius),
                1.0..=64.0,
                "Shadow rings: the widest filter, texels.",
            )),
            ring_reach: s.add(Spec::float(
                "r.shadows.search_reach",
                f64::from(ring_filter.search_reach),
                1.0..=1000.0,
                "Shadow rings: how far along the sun the blocker search looks, metres.",
            )),
            ring_bias: s.add(Spec::float(
                "r.shadows.bias",
                f64::from(ring_filter.bias),
                0.0..=16.0,
                "Shadow rings: depth bias, texels.",
            )),
            ring_normal: s.add(Spec::float(
                "r.shadows.normal_offset",
                f64::from(ring_filter.normal_offset),
                0.0..=16.0,
                "Shadow rings: normal offset, texels.",
            )),
            ring_contact: s.add(Spec::bool(
                "r.shadows.contact",
                ring_filter.contact_steps > 0,
                "Shadow rings: a short march through the depth buffer for what they are too coarse for.",
            )),
            ring_contact_steps: s.add(Spec::int(
                "r.shadows.contact_steps",
                8,
                1..=32,
                "Shadow rings: steps of the contact march.",
            )),
            ring_contact_reach: s.add(Spec::float(
                "r.shadows.contact_reach",
                f64::from(ring_filter.contact_reach),
                0.5..=32.0,
                "Shadow rings: how far the contact march goes, the ring's texels (at least 10 cm).",
            )),
            ring_contact_thickness: s.add(Spec::float(
                "r.shadows.contact_thickness",
                f64::from(ring_filter.contact_thickness),
                0.01..=4.0,
                "Shadow rings: how far behind what the depth buffer shows a step counts as blocked, metres.",
            )),
            ring_contact_far: s.add(Spec::float(
                "r.shadows.contact_far",
                f64::from(ring_filter.contact_far),
                1.0..=1000.0,
                "Shadow rings: how far from the camera the contact march goes on, metres.",
            )),
            ring_atlas: s.add(Spec::bool(
                "r.shadows.atlas",
                self.renderer.atlas_on,
                "Shadow rings: the lamps' shadows through a shadow atlas, the ones that show most.",
            )),
            ring_atlas_budget: s.add(Spec::int(
                "r.shadows.atlas_budget",
                self.renderer.atlas_budget as i64,
                0..=32,
                "Shadow atlas: faces a frame may draw.",
            )),
            ring_atlas_movers: s.add(Spec::int(
                "r.shadows.atlas_movers",
                self.renderer.atlas_mover_budget as i64,
                0..=32,
                "Shadow atlas: faces a frame may lay again with the movers over them.",
            )),
            ring_budget: s.add(Spec::int(
                "r.shadows.budget",
                self.renderer.ring_budget as i64,
                0..=32,
                "Shadow rings: rectangles a frame may draw for moves and changes.",
            )),
            ring_lod: s.add(Spec::float(
                "r.shadows.lod",
                f64::from(self.renderer.ring_lod),
                0.25..=8.0,
                "Shadow rings: the casters' LOD error, texels.",
            )),
            sky_real,
            liquid,
        });
        // FSR sharpened as registered (D-070): the first apply only runs for what forge.cfg and
        // --set changed.
        let sharpness = rs::FSR_SHARPEN.then_some(rs::FSR_SHARPNESS as f32);
        if let Some(fsr) = self.fsr.as_mut() {
            fsr.sharpness = sharpness;
        }
        if let Some(ffx) = self.ffx.as_mut() {
            ffx.sharpness = sharpness;
        }
        // Values from forge.cfg and --set reach the gallery at the first apply.
        self.vars_seen = 0;
    }

    /// Applies the settings that changed since the last call to the gallery's state.
    pub(crate) fn apply_vars(&mut self, ctx: &Context) {
        let s = &ctx.settings;
        let Some(v) = &self.vars else {
            return;
        };
        let on_screen = REFLECTION_MODES[s.get(v.reflection_mode)] == "screen";
        if on_screen {
            if let Err(error) = self
                .renderer
                .enable_screen_reflections(&ctx.device, &ctx.shaders)
            {
                tracing::error!(%error, "the screen's reflections could not be made");
                self.renderer.reflections_on_screen = false;
            }
        } else {
            self.renderer.reflections_on_screen = false;
        }
        self.renderer.cube_streets = self.scene.rays().is_none();
        if on_screen
            && !self.cubes_given
            && (!self.cube_volumes.is_empty() || self.renderer.cube_streets)
        {
            self.cubes_given = true;
            if let Err(error) = self.renderer.set_reflection_cubes(
                &ctx.device,
                &ctx.shaders,
                self.cube_volumes.clone(),
            ) {
                tracing::error!(%error, "the reflection cubes could not be made");
            }
        }
        self.renderer.cubes_on = s.get(v.reflection_cubes);
        self.renderer.cube_budget = s.get(v.cube_budget) as usize;
        self.renderer.cube_ambient = s.get(v.cube_ambient);
        self.renderer.set_cube_portals(s.get(v.cube_portals));
        self.renderer
            .set_cube_portals_by_light(s.get(v.cube_portals_by_light));
        self.renderer.set_cube_sky_mean(s.get(v.cube_sky));
        self.screen_gi_on = s.get(v.screen_gi);
        self.renderer.screen_gi_on = self.screen_gi_on && self.scene.rays().is_none();
        self.screen_gi_settings.radius = s.get(v.screen_gi_radius) as f32;
        self.screen_gi_settings.slices = s.get(v.screen_gi_slices) as u32;
        if self.screen_gi_on && self.screen_gi.is_none() && !self.screen_gi_failed {
            match forge_render::screen_gi::ScreenGi::new(
                &ctx.device,
                &ctx.shaders,
                self.screen_gi_extent,
            ) {
                Ok(gi) => self.screen_gi = Some(gi),
                Err(error) => {
                    tracing::error!(%error, "the near light from the screen could not be made");
                    self.screen_gi_failed = true;
                }
            }
        }
        if self.screen_gi.is_none() {
            self.renderer.screen_gi_on = false;
        }
        // The light the heights leave (D-108 step 6): where there are no rays, as the near light.
        let heights = s.get(v.height_light) && self.scene.rays().is_none();
        self.renderer.height_settings = forge_render::height_light::HeightLightSettings {
            reach: s.get(v.height_reach) as f32,
            reflectance: s.get(v.height_reflectance) as f32,
            wall_reflectance: s.get(v.height_wall_reflectance) as f32,
            ground_reflectance: s.get(v.height_ground_reflectance) as f32,
            closed_density: s.get(v.height_closed_density) as f32,
            directions: s.get(v.height_directions) as u32,
            steps: s.get(v.height_steps) as u32,
            street_cubes: s.get(v.height_street_cubes),
            cube_colour: s.get(v.height_cube_colour),
            cube_tint: s.get(v.height_cube_tint),
            bounce_blue: s.get(v.height_bounce_blue) as f32,
            plants: s.get(v.height_plants),
            panes: s.get(v.height_panes),
            lamps: s.get(v.height_lamps),
            crowns: s.get(v.height_crowns),
            undersides: s.get(v.height_undersides),
            walk: s.get(v.height_walk),
            spread: s.get(v.height_spread),
            ..self.renderer.height_settings
        };
        if heights
            && !self.height_light_failed
            && let Err(error) =
                self.renderer
                    .enable_height_light(&ctx.device, &ctx.shaders, self.screen_gi_extent)
        {
            tracing::error!(%error, "the light from the heights could not be made");
            self.height_light_failed = true;
        }
        self.renderer.height_light_on = heights && !self.height_light_failed;
        self.renderer.screen_steps = s.get(v.screen_steps) as u32;
        self.renderer.screen_thickness = s.get(v.screen_thickness) as f32;
        let rings = SHADOW_MODES[s.get(v.shadow_mode)] == "rings";
        if rings && !self.renderer.shadow_rings {
            if let Err(error) = self.renderer.enable_shadow_rings(&ctx.device, &ctx.shaders) {
                tracing::error!(%error, "the shadow rings could not be made");
            }
        } else if !rings {
            self.renderer.shadow_rings = false;
        }
        let seen = self.vars_seen;
        if seen == s.changes() {
            return;
        }
        let changed = |var: Var<bool>| s.changed_since(var, seen);
        // The anti-aliasing switched: the scene's size follows it, at the end.
        let mut refit = false;
        if s.changed_since(v.aa, seen)
            || s.changed_since(v.dlss_mode, seen)
            || s.changed_since(v.fsr_mode, seen)
        {
            let aa = s.get(v.aa);
            let dlaa_asked = matches!(aa, AA_DLAA | AA_DLSS);
            self.dlaa_on = dlaa_asked && self.dlaa.is_some();
            // DLAA, or DLSS rendering smaller in `r.dlss.mode` (#377); FSR in `r.fsr.mode`, or in
            // DLSS's place in the DLSS mode's own.
            self.dlss_mode = if aa == AA_DLSS {
                rs::dlss_mode_of(s.get(v.dlss_mode))
            } else {
                DlssMode::Dlaa
            };
            self.fsr_mode = if aa == AA_FSR {
                rs::fsr_mode_of(s.get(v.fsr_mode))
            } else {
                fsr_mode_for(self.dlss_mode)
            };
            // FSR where it is asked for, and in DLAA's place where the device has no DLSS (D-070):
            // made the first time it is wanted.
            let fsr_wanted = aa == AA_FSR || dlaa_asked && self.dlaa.is_none();
            if fsr_wanted && self.fsr.is_none() {
                match forge_render::FsrUpscaler::new(
                    &ctx.device,
                    &ctx.shaders,
                    forge_render::FsrMode::NativeAa,
                    ctx.extent(),
                ) {
                    Ok(fsr) => self.fsr = Some(fsr),
                    Err(error) => tracing::error!(%error, "r.aa: no FSR, no anti-aliasing"),
                }
            }
            // AMD's DLLs beside it as `--fsr-amd` asks (#361), looked for once.
            if fsr_wanted && self.fsr.is_some() && !self.ffx_tried {
                self.ffx_tried = true;
                self.ffx = crate::amd_fsr(self.args.fsr_amd, &ctx.device, ctx.extent());
            }
            self.fsr_on = fsr_wanted && self.fsr.is_some();
            if let Some(fsr) = self.fsr.as_mut().filter(|_| fsr_wanted) {
                fsr.reset_history();
            }
            if dlaa_asked && self.dlaa.is_none() {
                tracing::info!(
                    "r.aa dlaa: DLAA does not run here (the Streamline SDK and an RTX GPU), FSR instead"
                );
            }
            // The jitter only where something resolves it.
            self.taa.enabled = self.dlaa_on || self.fsr_on;
            self.taa.reset_history();
            refit = true;
        }
        if s.changed_since(v.aa, seen)
            || changed(v.fsr_sharpen)
            || s.changed_since(v.fsr_sharpness, seen)
        {
            // RCAS after FSR (D-070), on whichever FSR the anti-aliasing made, Forge's or the
            // DLLs' (#361).
            let sharpness = s
                .get(v.fsr_sharpen)
                .then_some(s.get(v.fsr_sharpness) as f32);
            if let Some(fsr) = self.fsr.as_mut() {
                fsr.sharpness = sharpness;
            }
            if let Some(ffx) = self.ffx.as_mut() {
                ffx.sharpness = sharpness;
            }
        }
        if s.changed_since(v.aa, seen) || s.changed_since(v.fsr_velocity_factor, seen) {
            // How soon Forge's FSR lets go of its history on moving pixels (D-070, #414), the
            // frame's and the tank's scene behind its water alike. AMD's DLLs keep their default:
            // it is set through `ffxConfigure`, which Forge does not load.
            let factor = s.get(v.fsr_velocity_factor) as f32;
            for fsr in [self.fsr.as_mut(), self.behind_aa.as_mut()]
                .into_iter()
                .flatten()
            {
                fsr.velocity_factor = factor;
            }
        }
        if changed(v.fuller_cutouts) {
            self.renderer.fuller_cutouts = s.get(v.fuller_cutouts);
        }
        if s.changed_since(v.aa_jitter, seen) {
            // Another set of positions: the upscaler's history was made of the other's.
            let native = rs::aa_jitter_of(s.get(v.aa_jitter));
            if self.taa.native_jitter != native {
                self.taa.native_jitter = native;
                self.taa.reset_history();
            }
        }
        if s.changed_since(v.tonemap, seen) {
            self.tonemap = rs::tonemap_of(s.get(v.tonemap));
        }
        if changed(v.bloom) || s.changed_since(v.bloom_strength, seen) {
            let strength = s.get(v.bloom_strength) as f32;
            self.taa.bloom_strength = strength;
            self.bloom_on = s.get(v.bloom) && strength > 0.0;
        }
        if s.changed_since(v.local, seen) {
            let local = s.get(v.local);
            self.local_settings.enabled = local > 0;
            self.local_settings.view = local == 2;
            let line = self.local_settings.line(self.local_middle());
            tracing::info!(%line, "local exposure");
        }
        if changed(v.ao) {
            self.ao_on = s.get(v.ao);
        }
        if s.changed_since(v.ao_radius, seen) {
            self.args.ao_radius = s.get(v.ao_radius) as f32;
        }
        if s.changed_since(v.texture_lod_bias, seen) {
            // The setting's bias, and the upscaler's own where it renders smaller.
            self.texture_bias = s.get(v.texture_lod_bias) as f32;
            self.renderer.texture_lod_bias = self.texture_bias + self.upscale_bias;
        }
        if s.changed_since(v.show_input, seen) {
            self.renderer.show_input = s.get(v.show_input).clamp(0, 6) as u32;
        }
        if s.changed_since(v.show_probes, seen) {
            self.probe_debug = s.get(v.show_probes).clamp(0, 3) as u32;
        }
        if s.changed_since(v.gi_reference, seen) {
            self.renderer.gi_reference = s.get(v.gi_reference).clamp(0, 8) as u32;
        }
        if s.changed_since(v.gi_trace, seen) {
            self.renderer.gi_trace = s.get(v.gi_trace);
        }
        if s.changed_since(v.gi_cache, seen) {
            self.cache_mode = s.get(v.gi_cache);
            // SHaRC indoors alone (D-090).
            if self.cache_mode == rs::GI_CACHE_AUTO {
                self.flags.0 |= CullFlags::SHARC_AUTO;
            } else {
                self.flags.0 &= !CullFlags::SHARC_AUTO;
            }
        }
        if s.changed_since(v.gi_probe_ahead, seen) {
            self.probe_ahead = s.get(v.gi_probe_ahead) as f32;
        }
        if s.changed_since(v.ao_ignore_nearer, seen) {
            self.ao_ignore_nearer = s.get(v.ao_ignore_nearer) as f32;
        }
        if s.changed_since(v.ao_contact, seen) {
            self.ao_contact = s.get(v.ao_contact) as f32;
        }
        if s.changed_since(v.ao_thin, seen) {
            self.ao_thin = s.get(v.ao_thin) as f32;
        }
        if changed(v.ao_thin_materials) {
            self.ao_thin_materials = s.get(v.ao_thin_materials);
        }
        if s.changed_since(v.exposure_brighten, seen) {
            self.auto_exposure.speed_brighten = s.get(v.exposure_brighten) as f32;
        }
        if s.changed_since(v.exposure_darken, seen) {
            self.auto_exposure.speed_darken = s.get(v.exposure_darken) as f32;
        }
        if s.changed_since(v.exposure_shade_adapt, seen) {
            self.auto_exposure.shade_adapt = s.get(v.exposure_shade_adapt) as f32;
        }
        if s.changed_since(v.exposure_night_floor, seen) {
            self.auto_exposure.night_floor = s.get(v.exposure_night_floor) as f32;
        }
        if s.changed_since(v.brightness, seen) {
            let now = s.get(v.brightness) as f32;
            self.auto_exposure.compensation += now - self.brightness;
            self.brightness = now;
        }
        if changed(v.probes) {
            self.probes_on = s.get(v.probes);
        }
        if changed(v.reflection_motion) {
            self.reflection_motion = s.get(v.reflection_motion);
        }
        if changed(v.decal_reflections) {
            self.renderer.decal_mirrors = s.get(v.decal_reflections);
        }
        if changed(v.ray_fade) {
            self.renderer.fade_rays = s.get(v.ray_fade);
        }
        if let Some(glass) = self.glass.as_mut() {
            glass.look.sheers = s.get(v.glass_sheers);
            glass.look.curtains = s.get(v.glass_curtains);
            glass.look.cubes = s.get(v.glass_cubes);
        }
        self.renderer.relief = forge_render::parallax::ReliefSettings {
            enabled: s.get(v.pom),
            steps: s.get(v.pom_steps) as u32,
            shadow_steps: s.get(v.pom_shadow_steps) as u32,
            fade: s.get(v.pom_fade) as f32,
            scale: s.get(v.pom_scale) as f32,
            micro_ao: s.get(v.micro_ao) as f32,
            micro_bump: s.get(v.micro_bump),
            ao_min: s.get(v.ao_material) == 1,
        };
        if changed(v.sky_light) {
            self.sky_light = s.get(v.sky_light);
        }
        if changed(v.sun_disc) {
            self.renderer.sun_angular_radius = if s.get(v.sun_disc) {
                forge_render::starfield::SUN_ANGULAR_RADIUS_1AU * self.sun_scale
            } else {
                0.0
            };
        }
        if s.changed_since(v.lod_error, seen) {
            self.args.lod_error = s.get(v.lod_error) as f32;
        }
        if s.changed_since(v.sw_raster, seen) {
            self.args.sw_raster = rs::sw_raster_of(s.get(v.sw_raster));
        }
        if changed(v.wireframe) {
            self.wireframe = s.get(v.wireframe);
        }
        for &(var, bit) in &v.bits {
            if changed(var) && self.flags.has(bit) != s.get(var) {
                self.flags.toggle(bit);
            }
        }
        if let Some(var) = v.shadow_history
            && s.changed_since(var, seen)
        {
            let history = s.get(var) as u32;
            for denoiser in &mut self.sun_shadows {
                denoiser.history = history;
            }
        }
        self.renderer.ring_filter = forge_render::shadow_rings::RingFilter {
            search_taps: s.get(v.ring_search_taps) as u32,
            filter_taps: s.get(v.ring_filter_taps) as u32,
            max_radius: s.get(v.ring_radius) as f32,
            search_reach: s.get(v.ring_reach) as f32,
            bias: s.get(v.ring_bias) as f32,
            normal_offset: s.get(v.ring_normal) as f32,
            contact_steps: if s.get(v.ring_contact) {
                s.get(v.ring_contact_steps) as u32
            } else {
                0
            },
            contact_reach: s.get(v.ring_contact_reach) as f32,
            contact_thickness: s.get(v.ring_contact_thickness) as f32,
            contact_far: s.get(v.ring_contact_far) as f32,
        };
        self.renderer.ring_budget = s.get(v.ring_budget) as usize;
        self.renderer.atlas_on = s.get(v.ring_atlas);
        self.renderer.atlas_budget = s.get(v.ring_atlas_budget) as usize;
        self.renderer.atlas_mover_budget = s.get(v.ring_atlas_movers) as usize;
        self.renderer.ring_lod = s.get(v.ring_lod) as f32;
        if s.changed_since(v.ring_lod, seen) {
            self.renderer.invalidate_shadow_rings();
        }
        if let Some(var) = v.denoiser
            && s.changed_since(var, seen)
        {
            let wanted = DENOISERS[s.get(var)];
            let index = self
                .sun_shadows
                .iter()
                .position(|d| d.kind().name().eq_ignore_ascii_case(wanted));
            match index {
                Some(index) => {
                    self.sun_shadows[index].reset_history();
                    self.sun_shadow_on = Some(index);
                }
                None if wanted == "none" => self.sun_shadow_on = None,
                None => tracing::info!("r.shadows.denoiser {wanted}: not here (no NRD?)"),
            }
        }
        if let Some(var) = v.sky_real
            && changed(var)
            && let Some(night) = self.night.as_mut()
        {
            night.show_real = s.get(var);
        }
        if let Some(var) = v.liquid
            && s.changed_since(var, seen)
        {
            self.liquid_mode = match s.get(var) {
                0 => forge_render::LiquidMode::Look,
                1 => forge_render::LiquidMode::Speed,
                _ => forge_render::LiquidMode::Landing,
            };
        }
        self.vars_seen = s.changes();
        if refit {
            // The device idle first: the images drawn at the old size go.
            ctx.device.wait_idle();
            if let Err(error) = self.fit_upscaler(ctx.extent(), false) {
                // Back to the output's size, every image with it, rather than sizes that differ.
                tracing::error!(%error, "r.aa: the mode could not switch, drawn at the window's size");
                self.dlss_mode = DlssMode::Dlaa;
                self.fsr_mode = FsrMode::NativeAa;
                if let Err(error) = self.fit_upscaler(ctx.extent(), true) {
                    tracing::error!(%error, "r.aa: the window's size failed too");
                }
            }
        }
    }
}

/// `r.reflections.mode`'s choices (D-108).
const REFLECTION_MODES: &[&str] = &["rays", "screen"];

/// `r.shadows.mode`'s choices (D-108).
const SHADOW_MODES: &[&str] = &["rays", "rings"];

/// `r.shadows.denoiser`'s choices: NVIDIA's SIGMA (where NRD's library is), AMD's FidelityFX,
/// none (the resolve's own ray a frame).
const DENOISERS: &[&str] = &["sigma", "ffx", "none"];
/// `r.show.liquid`'s choices: the tank's water as it looks, coloured by its speed, or by where
/// its rays land (#156).
const LIQUID_VIEWS: &[&str] = &["look", "speed", "landing"];

use forge_render::{DlssMode, FsrMode, SwRaster, Tonemap};

/// FSR's mode in DLSS `mode`'s place, where DLSS was asked for and cannot run (as the
/// asteroids').
fn fsr_mode_for(mode: DlssMode) -> FsrMode {
    match mode {
        DlssMode::Dlaa => FsrMode::NativeAa,
        DlssMode::Quality => FsrMode::Quality,
        DlssMode::Balanced => FsrMode::Balanced,
        DlssMode::Performance => FsrMode::Performance,
        DlssMode::UltraPerformance => FsrMode::UltraPerformance,
    }
}

/// `r.gi.cache`'s default (D-090): SHaRC indoors (`auto`); in a scripted run (no settings file,
/// `FORGE_CFG=none` or `--no-cfg`) the probes, its images the same from run to run (SHaRC's
/// voxels follow its insertion order), unless it sets `r.gi.cache` itself. The demo starts in
/// it, as the variable is not reported changed from its default.
pub(crate) fn gi_cache_default(settings: &forge_app::SettingsArgs) -> usize {
    if settings.cfg_path().is_none() {
        rs::GI_CACHE_OFF
    } else {
        rs::GI_CACHE_AUTO
    }
}
