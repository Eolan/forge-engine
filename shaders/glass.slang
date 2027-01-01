// Clear glass drawn over the resolved scene (D-065's part 4, the owner's choice of 2026-10-18).
// Driven by crates/forge-render/src/glass.rs.
//
// The panes of the houses whose rooms are built (the village's) leave the visibility pass: the
// resolve shades the room behind each window, and these passes lay the glass over it, after the
// sky's compose and the water, seen from the street or from the room:
// - `glass/requests`: the nearest pane at each pixel asks for its mirror ray, as the water does
//   (`trace_requested` in meshlet.rs traces it against the scene, which holds no glass): its
//   direction and the weight of what the ray meets in place of the sky the pane reflected. Its
//   own depth, tested and written, keeps the nearest pane's ray where two panes overlap.
// - `glass/draw`: every pane over what is behind it, premultiplied: the room dimmed by what the
//   glass lets through, the sky in the mirror direction added by the Fresnel term, hazed as the
//   compose hazes the rest. A lit room's glow fades in with distance, where the frame's lamps
//   (`lamps::nearest`) no longer light the room behind it: by its room lamp's share the frame
//   leaves unlit (#284), or by distance for a pane without one.
// Both test the frame's depth themselves (the glass writes none: TAA reprojects the room through
// it by the room's own depth).

import bindless;
import probes;
import reflection_cubes;
import skyframe;
import skyview;
import sh;

// Below this weight a mirror ray changes too little to trace (the water's).
static const float REQUEST_MIN_WEIGHT = 0.001;

// A window's reveal over its opening's width: seen aslant, the reveal's sides fill the pane and
// less of the room shows (#284: a lit room's glow from afar, matched against the rooms as drawn).
static const float REVEAL_DEPTH = 0.5;

// Each pane its own condition (#339, step 1 of research/glass-credibility.md): real panes are
// never in one plane, never alike and never clean, and a row of identical mirrors read as "too
// perfect". From a hash of the pane:
// - a tilt of up to PANE_TILT radians each way (a sash not quite square, a sealed unit bowed);
// - roller waves (toughened glass), a ripple of up to PANE_WAVE radians every PANE_WAVE_LENGTH
//   metres across and up, faded out where a pixel covers a quarter of a wave so it never
//   shimmers;
// - its reflectance at normal incidence: the look's for single glazing, PANE_DOUBLE_F0 times it
//   for double glazing's four surfaces (two panes in three), each give or take a tenth;
// - a haze, the film a pane gathers between cleanings: up to PANE_HAZE of what passes scattered
//   into a veil the sky lights, most panes near clean.
// The mirror rays follow the bent normal (`glass/requests` and `glass/draw` share it).
static const float PANE_TILT = 0.006;
static const float PANE_WAVE = 0.003;
static const float PANE_WAVE_LENGTH = 0.9;
static const float PANE_DOUBLE_F0 = 2.5;
static const float PANE_HAZE = 0.08;
static const float PI = 3.14159265;
// The sun's glint on a pane (#339, step 3): its disc in the pane's mirror direction, a
// normalised Blinn-Phong lobe no narrower than GLINT_ROUGHNESS (GGX's alpha), so that a glint
// covers a few pixels and turns with the pane's tilt and waves rather than sparkling. A shadow ray
// takes it away where the scene hides the sun (`glass/reflections`); below this share of the
// sun's light none is asked.
static const float GLINT_ROUGHNESS = 0.05;
static const float GLINT_MIN = 1e-4;
// What is behind varies (#339, step 4): a roller blind behind PANE_BLIND_SHARE of the panes, let
// down from the pane's top over a share between BLIND_SHORTEST and BLIND_LONGEST of its height,
// its fabric an off-white of its own, lit by the sky through the glass and glowing with its room's
// light. Its hem is a soft step a pixel wide, so it does not crawl. Panes under BLIND_MIN_HEIGHT
// metres (a transom) have none.
static const float PANE_BLIND_SHARE = 0.3;
static const float BLIND_SHORTEST = 0.15;
static const float BLIND_LONGEST = 0.75;
static const float BLIND_MIN_HEIGHT = 0.4;
// The share of the sky the window sees that reaches the blind past the reveal and the frame.
static const float BLIND_LIGHT = 0.6;
// What a blind's cloth lets through of the light on its far side (#424): a light-filtering roller
// blind's, a fifth. From the room a blind is lit by the daylight on its outer face through it, as
// well as by the room; lit by the room alone it read darker than the wall round it.
static const float BLIND_THROUGH = 0.2;
// A sheer behind the pane (D-080 step 2): the voile a household hangs across its windows so the
// street cannot see in (`GlassPanes::sheer`, the household's choice, not the pane's hash). Of the
// light that meets it, its open weave lets SHEER_DIRECT straight through (what is behind shows
// dimly), its threads scatter SHEER_DIFFUSE on to the other side and send SHEER_ALBEDO back. So
// it shows the daylight on its near face, the daylight through it from a room, and at night its
// room's lamp: SHEER_LAMP of the room's glow (`GlassVertex::glow`), from either side. A lamp
// whose glow is G gives the cloth about 1.75 G of light over pi directly and 2.6 G with what the
// room bounces: 0.30 x 2.6 through it to the street, 0.45 x 1.75 back into the room, 0.78 both.
// It hangs on the room's side of the glass and of a roller blind: from the street the blind
// hides it, from the room (told by the probes' rooms, as #424's blinds) it veils the blind too.
// It hangs in soft folds SHEER_FOLD metres apart, the cloth gathered by up to SHEER_GATHER more
// or less, faded out where a pixel covers a quarter of a fold so they never shimmer.
static const float SHEER_DIRECT = 0.25;
static const float SHEER_DIFFUSE = 0.30;
static const float SHEER_ALBEDO = 0.45;
static const float SHEER_LAMP = 0.78;
static const float SHEER_FOLD = 0.09;
static const float SHEER_GATHER = 0.22;

// Without probes (the tier without rays, a room's cube), the light a room sends back onto its
// window's cloths, as a share of the daylight on the window's outer face (#459): an estimate,
// fitted on the village's living room against the frame with rays, where the probes give both.
// Before, a sheer or a blind seen from its room took the open sky's light on its near face and no
// daylight through it: two to four times the frame with rays, and blue.
static const float ROOM_BACK = 0.08;
// Without probes, the daylight on a window's outer face that shows through its cloths from the
// room (#490): the share of the open sky's light the heights leave the pane (its own light, #465),
// times this, and no more than the whole. The cloths' own figures were fitted on the open sky's
// whole light, and against the frame with rays, where the probes light the pane's far side, they
// want more than the heights' share alone: fitted on the five windows of the village's living
// room at 15:00, noon and a low sun (the mean error 0.50 stops with the whole, 0.60 with the
// share alone, 0.24 with it times 1.6). Fitted again once a walk that runs out of cells counted
// as stopped (#491: the heights' light on those fronts came down, at a low sun most): 0.19 stops
// at 1.6, 0.16 at 1.8, 0.21 at 2.
static const float ROOM_FAR = 1.8;
// The same by night: the light a lit room's lamp sends onto its window's cloths, over its glow G
// (0.02 cd/m² a candela, `city-plan`'s ROOM_GLOW). A lamp of I candelas d metres from the window
// gives it I / (pi d²) over pi, half as much again with the room's bounces: 2.6 G at 3 m (the
// sheers' note above), 6 G at 2 m; the village's living room reads 8.5 G with rays. An estimate
// between them. Before, the cloths of a lit room seen from inside it were black.
static const float ROOM_LAMP = 5.0;
// Without probes, the level of the cubes a pane's mirror reads (#464): 0 is the cube's face as
// drawn, CUBE_LAST_LEVEL its roughest. A cube sees the street from its own point, not from the
// pane: read sharp, a tree's image stands where it does not.
static const float PANE_CUBE_LEVEL = 2.0;
// How far the light on a pane's cloths goes to the street cubes' colour (`HEIGHT_COLOUR_SHARE`).
static const float PANE_CUBE_COLOUR = 0.75;

// What the cubes show a pane at `p` (the scene frame) along its mirror direction `r`: rgb in the
// units of the sky's luminance times pi, and how much of the point they cover, 0 outside every
// volume. `cube_light` of meshlet.slang at one level: the ray goes to the volume's walls, and
// from the cube's point to there. A ray that leaves a house's outer face leads away from its
// rooms (`cube_pick`'s facing), so the street's cubes answer.
float4 pane_cube_light(CubeSet* set, float3 p, float3 r)
{
    uint below = uint(floor(PANE_CUBE_LEVEL));
    float3 toward = float3(abs(r.x) > 1e-6 ? r.x : 1e-6, abs(r.y) > 1e-6 ? r.y : 1e-6, abs(r.z) > 1e-6 ? r.z : 1e-6);
    uint found[CUBE_PICKED];
    float weight[CUBE_PICKED];
    float cover;
    cube_pick(set, p, r, false, found, weight, cover);
    float3 sum = float3(0.0);
    float total = 0.0;
    for (uint k = 0u; k < CUBE_PICKED; k++)
    {
        if (found[k] >= set[0].count)
            continue;
        Cube c = set[0].cubes[found[k]];
        float3 along = cube_turned(c, toward);
        along = float3(abs(along.x) > 1e-6 ? along.x : 1e-6, along.y, abs(along.z) > 1e-6 ? along.z : 1e-6);
        float3 from_inside = clamp(cube_turned(c, p), c.lo.xyz, c.hi.xyz);
        float3 a = (c.hi.xyz - from_inside) / along;
        float3 b = (c.lo.xyz - from_inside) / along;
        float3 far_side = max(a, b);
        float t = min(far_side.x, min(far_side.y, far_side.z));
        float3 d = normalize(cube_unturned(c, from_inside + along * t - cube_turned(c, c.center.xyz)));
        float2 uv = (float2(c.tile.xy) + cube_in_tile(d, below)) / float(CUBE_TILES);
        float w = weight[k];
        sum += w * g_sampled_images[NonUniformResourceIndex(set[0].image)].SampleLevel(g_samplers[SAMPLER_LINEAR_CLAMP], uv, PANE_CUBE_LEVEL).rgb;
        total += w;
    }
    return float4(total > 0.0 ? sum / total : float3(0.0), total > 0.0 ? cover : 0.0);
}

// A curtain drawn for the night (D-080 step 2): the lined drapes a household pulls across a
// window after dark (`GlassPanes::curtain`: whether, and the fabric's colour, the household's
// choice as the sheers are). It is opaque: CURTAIN_THROUGH of the light on its far side passes,
// in the fabric's colour, so a lit room behind it glows 0.1 to 1 cd/m² from the street
// (research/home-lighting.md §4.1: τ 0.02 to 0.1). By the sheers' note a lamp whose glow is G
// puts some 2.6 G over pi on the cloth: CURTAIN_LAMP = 0.04 × 2.6. From the room it is the
// cloth lit by the room, before the glass and whatever else hangs there. It hangs in deep folds
// CURTAIN_FOLD metres apart: more cloth where it gathers, which shows more of the room's light
// on its near face and lets less through; faded out as the sheer's.
static const float CURTAIN_THROUGH = 0.04;
static const float CURTAIN_LAMP = 0.1;
static const float CURTAIN_FOLD = 0.14;
static const float CURTAIN_GATHER = 0.35;
// The fabrics, by `GlassPanes::curtain`'s fraction (k / 8): cream, ochre, red, olive, blue,
// terracotta, beige and burgundy, their reflectances.
static const float3 CURTAIN_COLOURS[8] = {
    float3(0.62, 0.55, 0.42), float3(0.55, 0.36, 0.10), float3(0.42, 0.07, 0.05), float3(0.25, 0.28, 0.12),
    float3(0.12, 0.20, 0.38), float3(0.48, 0.20, 0.10), float3(0.50, 0.44, 0.34), float3(0.28, 0.05, 0.08),
};
// Grime without textures (#339, step 2's first part): a pane's haze varies over it in soft
// patches GRIME_PATCH metres across, between GRIME_LOW and GRIME_HIGH of its level (smudges and
// what a cleaning missed), and dust settles along its foot, up to GRIME_FOOT more over its lowest
// GRIME_FOOT_HEIGHT metres. Both are low in frequency: they do not sparkle.
static const float GRIME_PATCH = 0.35;
static const float GRIME_LOW = 0.4;
static const float GRIME_HIGH = 1.6;
static const float GRIME_FOOT = 0.12;
static const float GRIME_FOOT_HEIGHT = 0.12;

// Smooth value noise in [0, 1) over lattice cells of size 1.
float pane_noise(float3 p)
{
    float3 i = floor(p);
    float3 t = p - i;
    t = t * t * (3.0 - 2.0 * t);
    int3 c = int3(i);
    float corner[8];
    [unroll]
    for (uint k = 0; k < 8; k++)
    {
        int3 q = c + int3(k & 1u, (k >> 1) & 1u, k >> 2);
        uint h = asuint(q.x) * 0x8da6b343u ^ asuint(q.y) * 0xd8163841u ^ asuint(q.z) * 0xcb1ab31fu;
        h ^= h >> 16;
        h *= 0x7feb352du;
        h ^= h >> 15;
        corner[k] = float(h >> 8) * (1.0 / 16777216.0);
    }
    float x0 = lerp(lerp(corner[0], corner[1], t.x), lerp(corner[2], corner[3], t.x), t.y);
    float x1 = lerp(lerp(corner[4], corner[5], t.x), lerp(corner[6], corner[7], t.x), t.y);
    return lerp(x0, x1, t.z);
}

// Four numbers in [0, 1) from a pane's index and a salt (PCG's output permutation).
float4 pane_hash(uint pane, uint salt)
{
    float4 o;
    uint state = pane * 747796405u + salt * 2891336453u + 1u;
    [unroll]
    for (uint k = 0; k < 4; k++)
    {
        state = state * 747796405u + 2891336453u;
        uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
        o[k] = float((word >> 22u) ^ word) * (1.0 / 4294967296.0);
    }
    return o;
}

// Must match GpuGlassVertex in glass.rs: a triangle's corner, three to a triangle.
struct GlassVertex
{
    float4 position; // xyz: the scene's frame, metres; w: its pane's key, whose hash gives its
                     // condition (as bits, #338: the same each time a streamed set comes back)
    float4 normal;   // xyz: unit; either side is drawn; w: its pane, an index into
                     // `GlassFrame::panes` (as bits, #325)
    float4 glow;     // rgb: a lit room's light through the pane, cd/m² (0: a dark room); w: its
                     // room's lamp, an index into `GlassFrame::unlit` (as bits; ~0: none, #284)
};

// Must match GpuGlassFrame in glass.rs.
struct GlassFrame
{
    float4x4 view_proj;   // camera-relative, jitter included
    float4 camera;        // xyz: the camera in the scene's frame
    float4 look;          // x: the share the glass lets through besides what it reflects; y: its
                          // reflectance at normal incidence (F0); z, w: the distances over which
                          // the glow fades in, metres
    float sky_scale;      // pre-exposed luminance of a unit of the sky's table
    float exposure;       // pre-exposed per cd/m²
    uint depth;           // the frame's depth (sampled)
    uint unlit_count;     // the lamps `unlit` holds
    float width;
    float height;
    float4* panes;        // each pane's transform, three rows of a 3x4 matrix (glass.rs, `set_pane`, #325)
    GlassVertex* vertices;
    Sky* sky;             // the sky's frame block, for the haze
    float4* sky_light;    // the sky's irradiance, then its table's up and forward (sky.slang)
    float* unlit;         // the share of each lamp's light the frame leaves unlit (glass.rs, `set_unlit`)
    float4 sun;           // xyz: towards the sun, unit (#339's glints); w: 1 where the sheers
                          // are drawn, 0 without them (`GlassLook::sheers`)
    float4 sun_light;     // rgb: its pre-exposed illuminance through the air (0 below the horizon);
                          // w: 1 where the curtains are drawn, 0 without them (`GlassLook::curtains`)
    float4* pane_heights; // xy: each pane's lowest and highest corner as given (#339's blinds);
                          // z: its sheer, 0 or 1; w: its curtain, 0 or 1 + its colour / 8 (D-080);
                          // null without pane ids
    ProbeField* probes;   // D-109: or null; indoors, the room's probes replace the open sky
    uint* order;          // the triangles in the order drawn, farthest first: a pane's blend goes
                          // over those behind it (glass.rs, `back_to_front`)
    CubeSet* cubes;       // without probes, the reflection cubes a pane seen from the street
                          // mirrors (D-108, #464); null: none
    float4* pane_light;   // without probes, each pane's share of the open sky's irradiance on its
                          // outer face (rgb) and the frames it is the mean of (a): what the
                          // heights leave it (#465, height_light.slang `panes_main`); null: none
};

struct GlassPush
{
    GlassFrame* frame;
};

[[vk::push_constant]]
GlassPush glass_push;

struct GlassVaryings
{
    float4 position : SV_Position;
    float3 rel : REL;       // camera-relative, metres
    float3 normal : NORMAL;
    float4 glow : GLOW;     // rgb: the glow, its lamp's unlit share in; w: 1 where a lamp drives it
    nointerpolation uint pane : PANE; // its pane, for its span (#339)
    nointerpolation uint key : KEY;   // its pane's key, for its condition (#339, #338)
    float height : HEIGHT;  // the height of the corner as given, before its pane moved (#339's blinds)
    float3 lamp : LAMP;     // its room's glow whole, whatever the frame's lamps light (the sheers)
};

[shader("vertex")]
GlassVaryings vert_main(uint vertex : SV_VertexID)
{
    GlassFrame* f = glass_push.frame;
    GlassVertex v = f[0].vertices[f[0].order[vertex / 3] * 3 + vertex % 3];
    // Where its pane is now (#325): moved, or hidden by a zero transform (every corner at one
    // point, so the triangle covers nothing).
    uint pane = asuint(v.normal.w) * 3;
    float4 r0 = f[0].panes[pane];
    float4 r1 = f[0].panes[pane + 1];
    float4 r2 = f[0].panes[pane + 2];
    float4 p = float4(v.position.xyz, 1.0);
    float3 at = float3(dot(r0, p), dot(r1, p), dot(r2, p));
    float3 rel = at - f[0].camera.xyz;
    GlassVaryings o;
    o.position = mul(f[0].view_proj, float4(rel, 1.0));
    o.rel = rel;
    o.normal = float3(dot(r0.xyz, v.normal.xyz), dot(r1.xyz, v.normal.xyz), dot(r2.xyz, v.normal.xyz));
    o.pane = asuint(v.normal.w);
    o.key = asuint(v.position.w);
    o.height = v.position.y;
    // A pane whose room has a lamp glows with the share of its light the frame's lamps leave
    // unlit (#284), at any distance; the others fade in by distance.
    uint lamp = asuint(v.glow.w);
    o.lamp = v.glow.rgb;
    o.glow = float4(v.glow.rgb, 0.0);
    if (lamp < f[0].unlit_count)
        o.glow = float4(v.glow.rgb * f[0].unlit[lamp], 1.0);
    return o;
}

// Whether the frame's surface at the pixel stands in front of the pane (reversed-Z: nearer is
// greater): a wall, a frame's bar, a figure in the street.
bool hidden(GlassFrame* f, float4 position)
{
    float scene = g_sampled_images_r[NonUniformResourceIndex(f[0].depth)].Load(int3(int2(position.xy), 0));
    return position.z < scene;
}

// The light on a pane, seen from the camera.
struct GlassLight
{
    float3 mirror;   // the mirror direction
    float fresnel;   // Schlick's
    float through;   // the share of what is behind that passes
    float distance;  // metres from the camera
    float room;      // the share of the pane the room behind shows through, past its reveal
    float4 air;      // the haze between the camera and the pane
    float3 normal;   // the pane's, bent by its condition, towards the camera
    float haze;      // the share of what passes its haze scatters (#339)
    float3 glint;    // the sun's light it reflects towards the camera, pre-exposed, hazed (#339)
    float blind;     // how much of it a roller blind behind covers here, 0 to 1 (#339)
    float3 blind_albedo;
    float sheer;     // whether a sheer hangs behind it, 0 or 1 (D-080)
    float gather;    // how much more (or less) of the cloth its folds gather here, -1 to 1
    float curtain;   // whether a curtain is drawn behind it, 0 or 1 (D-080)
    float3 curtain_albedo;
    float drape;     // how much more (or less) of the curtain its folds gather here, -1 to 1
    bool inside;     // seen from behind its pane as given (the modules' glass faces the street):
                     // from the room a curtain hangs before the glass
};

GlassLight glass_light(GlassFrame* f, GlassVaryings input)
{
    GlassLight o;
    o.distance = length(input.rel);
    float3 v = -input.rel / max(o.distance, 1e-4);
    // The pane's condition (#339): its tilt and roller waves bend its normal in its own plane.
    float3 n = normalize(input.normal);
    float4 h = pane_hash(input.key, 0u);
    float4 w = pane_hash(input.key, 1u);
    float3 up = abs(n.y) < 0.95 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
    float3 across = normalize(cross(up, n));
    float3 rise = cross(n, across);
    float3 world = input.rel + f[0].camera.xyz;
    float footprint = max(length(ddx(input.rel)), length(ddy(input.rel)));
    float fade = saturate(1.0 - footprint / (0.25 * PANE_WAVE_LENGTH));
    float2 waves = sin(float2(dot(world, across), dot(world, rise)) * (2.0 * PI / PANE_WAVE_LENGTH) + w.xy * (2.0 * PI));
    float2 lean = (h.xy * 2.0 - 1.0) * PANE_TILT + waves * w.zw * (PANE_WAVE * fade);
    n = normalize(n + across * lean.x + rise * lean.y);
    o.inside = dot(n, v) < 0.0;
    // Either side: the street's or the room's.
    if (dot(n, v) < 0.0)
        n = -n;
    o.normal = n;
    float nv = saturate(dot(n, v));
    float f0 = f[0].look.y * (h.z < 1.0 / 3.0 ? 1.0 : PANE_DOUBLE_F0) * (0.9 + 0.2 * w.x);
    o.fresnel = f0 + (1.0 - f0) * pow(1.0 - nv, 5.0);
    o.mirror = normalize(reflect(-v, n));
    // Its haze in soft patches (#339's grime), and the dust along its foot below.
    float patches = pane_noise(world / GRIME_PATCH + w.xyz * 17.0);
    o.haze = PANE_HAZE * h.w * h.w * lerp(GRIME_LOW, GRIME_HIGH, patches);
    // Its blind, if it has one (#339): down from the pane's top to its hem.
    o.blind = 0.0;
    o.blind_albedo = float3(0.0);
    o.sheer = 0.0;
    o.gather = 0.0;
    o.curtain = 0.0;
    o.curtain_albedo = float3(0.0);
    o.drape = 0.0;
    if (f[0].pane_heights != nullptr)
    {
        float4 pane = f[0].pane_heights[input.pane];
        float2 span = pane.xy;
        // Its sheer (D-080): three waves of folds across it, out of step from pane to pane.
        if (pane.z > 0.0 && f[0].sun.w > 0.0)
        {
            o.sheer = pane.z;
            float x = dot(world, across) * (2.0 * PI / SHEER_FOLD);
            float folds = 0.5 * sin(x + w.y * (2.0 * PI)) + 0.3 * sin(x * 0.37 + w.z * (2.0 * PI)) + 0.2 * sin(x * 0.61 + w.w * (2.0 * PI));
            o.gather = folds * saturate(1.0 - footprint / (0.25 * SHEER_FOLD));
        }
        // Its curtain, drawn for the night: its colour, and its deep folds.
        if (pane.w >= 1.0 && f[0].sun_light.w > 0.0)
        {
            o.curtain = 1.0;
            o.curtain_albedo = CURTAIN_COLOURS[uint(frac(pane.w) * 8.0 + 0.5) & 7u];
            float x = dot(world, across) * (2.0 * PI / CURTAIN_FOLD);
            float folds = 0.6 * sin(x + h.x * (2.0 * PI)) + 0.4 * sin(x * 0.43 + h.y * (2.0 * PI));
            o.drape = folds * saturate(1.0 - footprint / (0.25 * CURTAIN_FOLD));
        }
        o.haze += GRIME_FOOT * h.z * (1.0 - saturate((input.height - span.x) / GRIME_FOOT_HEIGHT));
        float4 k = pane_hash(input.key, 2u);
        if (k.x < PANE_BLIND_SHARE && span.y - span.x > BLIND_MIN_HEIGHT)
        {
            float hem = span.y - lerp(BLIND_SHORTEST, BLIND_LONGEST, k.y) * (span.y - span.x);
            float step = max(fwidth(input.height), 1e-4);
            o.blind = saturate((input.height - hem) / step + 0.5);
            o.blind_albedo = lerp(float3(0.82, 0.78, 0.70), float3(0.72, 0.75, 0.78), k.z) * lerp(0.65, 0.9, k.w);
        }
    }
    o.through = (1.0 - o.fresnel) * f[0].look.x;
    // The share of the pane through which the room shows rather than its reveal's sides.
    float tan_view = sqrt(max(1.0 - nv * nv, 0.0)) / max(nv, 1e-3);
    o.room = saturate(1.0 - REVEAL_DEPTH * tan_view);
    float2 uv = saturate(input.position.xy / float2(f[0].width, f[0].height));
    o.air = aerial_at(f[0].sky, uv, o.distance * 0.001);
    // The sun's glint: E D(h) F(v·h) / (4 n·v), the lobe's peak normalised.
    o.glint = float3(0.0);
    float3 sun = f[0].sun.xyz;
    float nl = dot(n, sun);
    if (nl > 0.0 && any(f[0].sun_light.rgb > 0.0))
    {
        float3 half_vector = normalize(sun + v);
        float alpha2 = GLINT_ROUGHNESS * GLINT_ROUGHNESS;
        float power = 2.0 / alpha2 - 2.0;
        float d = (power + 2.0) / (2.0 * PI) * pow(saturate(dot(n, half_vector)), power);
        float vh = saturate(dot(v, half_vector));
        float fresnel = f0 + (1.0 - f0) * pow(1.0 - vh, 5.0);
        o.glint = f[0].sun_light.rgb * (d * fresnel / (4.0 * max(nv, 0.05))) * o.air.a;
    }
    return o;
}

struct RequestTargets
{
    float4 mirror : SV_Target0;
    float4 sun : SV_Target1;
};

[shader("fragment")]
RequestTargets request_main(GlassVaryings input)
{
    GlassFrame* f = glass_push.frame;
    if (hidden(f, input.position))
        discard;
    GlassLight l = glass_light(f, input);
    // What the ray meets replaces the sky `draw_main` reflected, by the same weight; a shadow ray
    // takes the sun's glint away where the scene hides the sun (#339).
    // From its room a drawn curtain hides the glass and its reflection (D-080).
    float weight = l.curtain > 0.0 && l.inside ? 0.0 : l.fresnel * l.air.a;
    if (l.curtain > 0.0 && l.inside)
        l.glint = float3(0.0);
    RequestTargets o;
    o.mirror = weight >= REQUEST_MIN_WEIGHT ? float4(l.mirror, weight) : float4(0.0);
    o.sun = max(l.glint.r, max(l.glint.g, l.glint.b)) >= GLINT_MIN ? float4(l.glint, 1.0) : float4(0.0);
    return o;
}

[shader("fragment")]
float4 draw_main(GlassVaryings input) : SV_Target0
{
    GlassFrame* f = glass_push.frame;
    if (hidden(f, input.position))
        discard;
    GlassLight l = glass_light(f, input);
    float4 up_table = f[0].sky_light[SH_COEFFICIENTS];
    float3 forward = f[0].sky_light[SH_COEFFICIENTS + 1].xyz;
    float3 sky_pi = sky_view_luminance(uint(up_table.w + 0.5), up_table.xyz, forward, l.mirror) * PI;
    float3 sky_diffuse_pi = sh_irradiance(f[0].sky_light, l.normal);
    float3 mirror_pi = sky_pi;
    float3 diffuse_pi = sky_diffuse_pi;
    // The light on a blind's far side, which its cloth lets through (#424): the probes' there,
    // the open sky's without them (#459).
    float3 far_pi = float3(0.0);
    // Whether the pane is seen from its room: the probes' rooms tell; without them, a pane seen
    // from behind its glass is (the modules' glass faces the street, #459).
    bool from_room = false;
    // D-109: when probes are bound, panes facing an enclosed room take the room's probes for
    // their mirror term and local probe irradiance for their haze veil & blinds instead of the
    // open sky (preventing white sky glare on interior windows & halls).
    if (f[0].probes != nullptr)
    {
        float3 world = input.rel + f[0].camera.xyz;
        float3 v = -input.rel / max(l.distance, 1e-4);
        float3 open_r = sh_irradiance(f[0].sky_light, l.mirror);
        float3 toward_r;
        float sky_limit;
        diffuse_pi = probe_irradiance_mirror(
            f[0].probes, world, l.normal, l.normal, v, sky_diffuse_pi, l.mirror, open_r, toward_r, sky_limit);
        mirror_pi = lerp(toward_r, sky_pi, sky_limit);
        // The blind's other face from the room (#424): the daylight on the window, which its
        // cloth lets through. From the street the room's light through it is little next to the
        // daylight on its near face, so the far side is read from a room alone.
        if ((l.blind > 0.0 || l.sheer > 0.0 || l.curtain > 0.0) && room_weight(f[0].probes, world, l.normal, v) >= 0.5)
        {
            from_room = true;
            float3 open_far = sh_irradiance(f[0].sky_light, -l.normal);
            far_pi = probe_irradiance(f[0].probes, world, -l.normal, -l.normal, -v, open_far);
            // No more than twice the open sky's on that face: a lookup that strays (a probe in a
            // reveal) cannot light the cloth past the daylight.
            far_pi = min(far_pi, 2.0 * max(open_far, float3(0.0)));
        }
    }
    else if (l.inside)
    {
        // Without probes (#459): the daylight on the window's outer face comes through the cloth,
        // and its near face takes what the room sends back of it, not the open sky's light on a
        // face that looks into a room. A bare pane too (#463): from its room its mirror direction
        // points into the room, and with the open sky there it laid a pale blue veil over the
        // garden (the living room's bare windows 1 800 and 2 253 cd/m2 where the frame with rays
        // has 970 and 1 700; 916 and 1 555 now), and the hall's fanlight was a blue pane.
        from_room = true;
        far_pi = max(sh_irradiance(f[0].sky_light, -l.normal), float3(0.0));
        // Of that daylight, what the heights leave the pane (#490), as its cloths take it seen
        // from the street (#465): with the open sky's whole, a sheer seen from its room stood
        // 1.3 to 2.1 times the frame with rays at 15:00 where trees or the street's other side
        // shade its front, and 1.6 to 2 times at a low sun.
        if (f[0].pane_light != nullptr)
        {
            float4 left = f[0].pane_light[input.pane];
            if (left.a > 0.0)
                far_pi *= min(ROOM_FAR * max(left.rgb, float3(0.0)), float3(1.0));
        }
        // The room's lamp too, as `lamp` below, in the sky's units. All of it stays in this
        // branch: with probes the pass's arithmetic is as it was, to the bit.
        float3 room_lamp = input.lamp
            * (f[0].exposure * (input.glow.w > 0.5 ? 1.0 : smoothstep(f[0].look.z, f[0].look.w, l.distance)));
        diffuse_pi = ROOM_BACK * far_pi + ROOM_LAMP * room_lamp * (PI / max(f[0].sky_scale, 1e-20));
        // And the glass mirrors its room, as with the probes (D-109), not the sky at the horizon.
        mirror_pi = diffuse_pi;
    }
    else if (f[0].cubes != nullptr || f[0].pane_light != nullptr)
    {
        // Without probes, from the street. The light on its cloths and its haze is what the
        // heights leave its outer face (#465), as the wall round it takes it: with the open
        // sky's whole amount a sheer was lit 1.15 to 1.6 times as the wall it hangs in.
        if (f[0].pane_light != nullptr)
        {
            float4 left = f[0].pane_light[input.pane];
            if (left.a > 0.0)
                diffuse_pi *= max(left.rgb, float3(0.0));
        }
        if (f[0].cubes != nullptr)
        {
            // Without probes, from the street (#464): the pane mirrors what it faces, which the
            // street cubes hold where one stands, as with probes it takes the probes' light toward
            // its mirror direction; the open sky where none covers it. From the street that
            // direction is level and meets the trees and the houses across the way, not the
            // horizon's sky, the brightest of the dome, of which a double pane sends back a fifth:
            // the windows of a shaded front were flat pale blue panes, brighter than their rooms.
            float3 world = input.rel + f[0].camera.xyz;
            float4 faced = pane_cube_light(f[0].cubes, world, l.mirror);
            mirror_pi = lerp(sky_pi, faced.rgb, faced.a);
            // And the light on its cloths and its haze keeps the open sky's amount and takes the
            // street cubes' colour, as the wall round it does (#420, `HEIGHT_COLOUR_SHARE` in
            // meshlet.slang): a sheer in a shaded front was the sky's blue in a wall that is not.
            float4 round = cube_ambient_among(f[0].cubes, world, l.normal, false, false);
            float amount = dot(round.rgb, float3(0.2126, 0.7152, 0.0722));
            if (round.a > 0.0 && amount > 1e-5)
                diffuse_pi = lerp(diffuse_pi, round.rgb * (dot(diffuse_pi, float3(0.2126, 0.7152, 0.0722)) / amount), PANE_CUBE_COLOUR * round.a);
        }
    }
    float3 sky = mirror_pi * (f[0].sky_scale / PI);
    // The pane's haze (#339): what it scatters of what passes is taken from the room behind and
    // given back as a veil the local light illuminates, as a white diffuser would be.
    // A sheer behind it (D-080): what its weave lets straight through, less where it gathers.
    float cloth_share = 1.0 + SHEER_GATHER * l.gather;
    float direct = 1.0 - l.sheer * (1.0 - SHEER_DIRECT * (2.0 - cloth_share));
    float through = l.through * (1.0 - l.haze) * (1.0 - l.blind) * direct * (1.0 - l.curtain);
    float alpha = 1.0 - through;
    float3 sky_diffuse = diffuse_pi * (f[0].sky_scale / PI);
    float3 veil = l.haze * l.through * sky_diffuse;
    // A blind behind it (#339): its fabric lit by the sky the window sees, through the glass, and
    // through the cloth by the light on its far side (#424), in the cloth's own hue: what passes a
    // fabric takes its colour.
    float3 cloth = l.blind_albedo / max(dot(l.blind_albedo, float3(0.2126, 0.7152, 0.0722)), 1e-3);
    float far = dot(far_pi, float3(0.2126, 0.7152, 0.0722)) * (f[0].sky_scale / PI);
    far = isfinite(far) ? max(far, 0.0) : 0.0;
    float3 blind = (l.blind * l.through * BLIND_LIGHT) * (l.blind_albedo * sky_diffuse + (BLIND_THROUGH * far) * cloth);
    float fade = input.glow.w > 0.5 ? 1.0 : smoothstep(f[0].look.z, f[0].look.w, l.distance);
    float3 glow = input.glow.rgb * (f[0].exposure * fade * l.room);
    float3 lamp = input.lamp * (f[0].exposure * (input.glow.w > 0.5 ? 1.0 : fade));
    // A curtain drawn behind it, seen from the street: its room's lamp through it in the fabric's
    // colour, thinner where it gathers less, and the sky's light on its near face through the
    // glass. What is in front of it (the blind, the sheer) shows over it; the room's glow is its.
    float3 drape = float3(0.0);
    if (l.curtain > 0.0)
    {
        float3 hue = l.curtain_albedo / max(dot(l.curtain_albedo, float3(0.2126, 0.7152, 0.0722)), 1e-3);
        drape = (1.0 - CURTAIN_GATHER * l.drape) * CURTAIN_LAMP * lamp * hue
            + (1.0 + CURTAIN_GATHER * l.drape) * BLIND_LIGHT * l.curtain_albedo * sky_diffuse;
        glow = float3(0.0);
    }
    // The sheer where no blind hides it: the light on its near face sent back, the daylight on
    // its far side scattered through (from a room, as the blind's) and its room's lamp, at any
    // distance; the room's glow past it is what its weave lets through. A curtain drawn behind it
    // lights it in the lamp's place.
    float3 voile = float3(0.0);
    if (l.sheer > 0.0)
    {
        float3 behind = l.curtain > 0.0 ? SHEER_DIFFUSE * drape : SHEER_LAMP * lamp;
        float3 near = SHEER_ALBEDO * sky_diffuse + SHEER_LAMP * lamp;
        if (from_room)
        {
            // Before the glass and the blind: the room's light on it whole, the daylight through
            // the glass, past the blind's cloth where it hangs, then through its own; and the
            // blind behind it shows through its weave.
            float passed = l.through * BLIND_LIGHT * SHEER_DIFFUSE * lerp(1.0, BLIND_THROUGH, l.blind);
            voile = (l.sheer * cloth_share) * (near + passed * far * float3(1.0));
            blind *= direct;
        }
        else
        {
            // Behind the glass, its reveal and the blind.
            voile = (l.sheer * (1.0 - l.blind) * l.through * cloth_share) * (BLIND_LIGHT * SHEER_ALBEDO * sky_diffuse + behind);
        }
        glow *= direct;
    }
    // The curtain behind the glass, the blind and the sheer's weave (from the street).
    float3 curtain = l.curtain * (1.0 - l.blind) * l.through * direct * drape;
    float mirror = l.fresnel;
    float3 glint = l.glint;
    if (l.curtain > 0.0 && l.inside)
    {
        // From its room it hangs before all of them, the glass's reflection too: the room's light
        // on its near face, more where it gathers, and the daylight through the glass, the blind
        // and itself.
        float3 hue = l.curtain_albedo / max(dot(l.curtain_albedo, float3(0.2126, 0.7152, 0.0722)), 1e-3);
        float passed = l.through * BLIND_LIGHT * CURTAIN_THROUGH * lerp(1.0, BLIND_THROUGH, l.blind);
        curtain = (1.0 + CURTAIN_GATHER * l.drape) * l.curtain_albedo * sky_diffuse + (passed * far) * hue;
        mirror = 0.0;
        glint = float3(0.0);
        veil = float3(0.0);
        blind = float3(0.0);
        voile = float3(0.0);
    }
    // Over what is behind, by what the pane stops: its reflection, its veil and the glow, hazed,
    // and the haze in front of it that the blend would dim with the room.
    float3 colour = (mirror * sky + veil + blind + voile + curtain + glow) * l.air.a + l.air.rgb * (f[0].sky_scale * alpha);
    // The sun's glint, hazed already; `glass/reflections` takes it away where the sun is hidden.
    if (max(glint.r, max(glint.g, glint.b)) >= GLINT_MIN)
        colour += glint;
    return float4(min(colour, 32768.0), alpha);
}
