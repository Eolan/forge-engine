// The lamps by ReSTIR DI (D-065): NVIDIA's RTXDI library resamples, per pixel, one light sample
// of the lamps over this frame's candidates, the pixel's last frame and its neighbours' (Bitterli
// et al. 2020), and the resolve lights the pixel with it (`lamps_at`). With `--street-restir` the
// street lamps alone (`RestirFrame::outside_only`), every one however far, the light lists the
// houses' (the owner's option 2 of 2026-10-18: a far street keeps its light; not the default
// until its light has a denoiser, it sparkles); with `--lamp-restir` every lamp, D-065's
// comparison with the light lists.
//
// RTXDI stays outside Forge's code (its licence, D-065): this file is Forge's side of its
// application bridge (the `RAB_*` functions it calls), and the compiler finds its headers in
// `rtxdi-sdk/Include` (crates/forge-gpu/src/shader.rs, `SDK_INCLUDES`). Without that directory
// this file is never compiled and the switch is absent.
//
// - The candidates are `RestirFrame::candidates` points of the lamps of the pixel's place, its
//   light lists (`lamp_place`): of lamps picked uniformly, or of every one in turn when there are
//   no more; `RestirFrame::column_candidates` where the place's lamps are its column's in the
//   frame's grid (#386), whose reach meets the pixel's 8 m column.
// - A lamp is a sphere sampled by solid angle, or a flat piece's rectangle sampled by area
//   (`lamp_flat`); its sample's light is the lamp's luminance by the cosine, let go at its reach
//   as `lamp_add` lets it go, and none where the lamp does not light the surface's place (its
//   room, its storey band).
// - One shadow ray to the chosen candidate, one to the sample the resampling keeps: the latter's
//   light, times its reservoir's weight, is the pixel's lamps' light.
// - The buffers are by device address: the reservoirs, the neighbours' offsets and the surfaces
//   of this frame and the last, which the temporal and spatial reuse read back.

#include "meshlet.slang"

#define RTXDI_ENABLE_PRESAMPLING 0
#include "Rtxdi/RtxdiParameters.h"
#include "Rtxdi/Utils/RandomSamplerState.hlsli"
#include "Rtxdi/DI/Reservoir.hlsli"
#include "Rtxdi/DI/ReSTIRDIParameters.h"

// How the last frame's reservoirs are reused (`restir_reuse`). Forge's own, not RTXDI's parameter
// blocks, whose layouts change with its versions. Mirrors `GpuReuse` in restir.rs.
struct RestirReuse
{
    float depth_threshold;           // how far a neighbour's depth (relative) and normal (a cosine) may stray
    float normal_threshold;
    float radius;                    // pixels round the pixel the neighbours come from
    uint max_history;                // the most frames a reservoir's history counts
    uint samples;                    // the last frame's reservoirs taken, the pixel's own first
    uint disocclusion_samples;       // the neighbours taken where the last frame shows nothing of the pixel
    uint pad0;
    uint pad1;
};

// Mirrors `GpuRestirFrame` in crates/forge-render/src/restir.rs.
struct RestirFrame
{
    float4x4 clip_from_relative;     // this frame's view-projection, unjittered, camera-relative
    float4x4 previous_from_current;  // the previous frame's unjittered clip from this frame's (TAA's)
    RTXDI_RuntimeParameters runtime;
    RTXDI_ReservoirBufferParameters reservoir_params;
    RestirReuse reuse;
    RTXDI_PackedDIReservoir* reservoirs; // two arrays, `current` and the other
    float2* neighbor_offsets;        // the spatial reuse's, in the unit disc
    uint4* surfaces;                 // per pixel of the two frames: the scene's frame (xyz, a float's bits), the normal (w, octahedral, 16 bits each)
    uint* places;                    // per pixel of the two frames: region | other << 16 (`RESTIR_NO_REGION`), or ~0 where nothing was drawn
    uint* channels;                  // per pixel of the two frames: its surface's lamps' channels (`lamp_takes`)
    uint* to_previous;               // per lamp of this frame, its index the frame before, or ~0
    uint* to_current;                // per lamp of the frame before, its index in this one, or ~0
    uint surface_width;              // pixels a row of `surfaces` holds
    uint surface_pitch;              // pixels a frame of `surfaces` holds
    uint current;                    // the array this frame writes, 0 or 1: the other is the last frame's
    uint candidates;                 // the initial candidates a pixel takes
    uint history;                    // 1: the last frame's arrays hold what it wrote (not the first frame, a cut or a new size)
    uint outside_only;               // 1: the street lamps alone (`lamp_outside`), the light lists the rest; 0: every lamp
    uint first_lamp;                 // the frame's lamps from this one on, the lists the nearer (#372, `lamp_by_restir`); 0: every lamp
    uint column_candidates;          // the initial candidates where the pixel's lamps are its grid column's (#386, `Frame::near_lamps`): all in reach
};

struct RestirPush
{
    Frame* frame;
    ProbeField* probes;  // the probes' regions (D-068), as the resolve has them, or null: no places
    RestirFrame* restir;
    uint vis_image;      // sampled (u32): the visibility buffer
    uint light_image;    // storage (rgba16f): the lamps' light on the pixel in lux (rgb), the lamp it came from + 1 (a, 0: none)
    uint width;
    uint height;
    uint diffuse_image;  // storage (rgba16f): the diffuse light for REBLUR (#372), by the shading normal, lux over RESTIR_DENOISE_SCALE in YCoCg (rgb), the distance to the sample's point normalised as REBLUR reads it (a)
    uint specular_image; // storage (rgba16f): the highlight over the surface's directional albedo (`environment_specular`), likewise, the distance normalised for its roughness (a)
    uint guide_image;    // storage (rgba16f): REBLUR's guide, the shading normal (xyz) and the linear roughness (w) both were lit with
    uint pad0;
    uint pad1;
    uint pad2;
    float4 hit_distance; // REBLUR's normalisation of that distance (A, B, C: `diffuse_bounce::HIT_DISTANCE`); w unused
};

[[vk::push_constant]]
RestirPush restir_push;

// RTXDI's reservoirs, read and written as D3D12 reads and writes a buffer: past the two arrays a
// read gives an empty reservoir and a write is dropped. A guard: RTXDI 3.1's pairwise reuse
// loaded the reservoir of the pixel it reprojected to even where it found no surface there, off
// the screen, and by device address Vulkan faulted and lost the device in the Bistro and the rooms
// (#372). The passes used now load one only where they found a surface.
//
// While `g_restir_last_frame` is set, RTXDI's spatial pass reads the last frame's reservoirs as if
// they were this frame's (`restir_reuse`): they are given as `restir_carried` carries them over.
static bool g_restir_last_frame = false;

struct RestirReservoirs
{
    __subscript(uint i) -> RTXDI_PackedDIReservoir
    {
        get
        {
            RestirFrame* r = restir_push.restir;
            if (i < 2u * r->reservoir_params.reservoirArrayPitch)
                return g_restir_last_frame ? restir_carried(r->reservoirs[i]) : r->reservoirs[i];
            RTXDI_PackedDIReservoir none;
            none.lightData = 0u;
            none.uvData = 0u;
            none.mVisibility = 0u;
            none.distanceAge = 0u;
            none.targetPdf = 0.0;
            none.weight = 0.0;
            return none;
        }
        set
        {
            RestirFrame* r = restir_push.restir;
            if (i < 2u * r->reservoir_params.reservoirArrayPitch)
                r->reservoirs[i] = newValue;
        }
    }
};
static RestirReservoirs g_restir_reservoirs;

#define RTXDI_LIGHT_RESERVOIR_BUFFER g_restir_reservoirs
#define RTXDI_NEIGHBOR_OFFSETS_BUFFER (restir_push.restir->neighbor_offsets)

// `RestirFrame::places`' code for REGION_NONE, and for a pixel where nothing was drawn.
static const uint RESTIR_NO_REGION = 0xFFFEu;
static const uint RESTIR_EMPTY = 0xFFFFFFFFu;

// A reservoir of the last frame as one of this frame's: its history held to the settings', its lamp
// under this frame's index, no sample where the lamp is no longer kept.
RTXDI_PackedDIReservoir restir_carried(RTXDI_PackedDIReservoir stored)
{
    uint history = (stored.mVisibility >> RTXDI_PackedDIReservoir_MShift) & RTXDI_PackedDIReservoir_MaxM;
    stored.mVisibility = (stored.mVisibility & RTXDI_PackedDIReservoir_VisibilityMask)
        | (min(history, restir_push.restir->reuse.max_history) << RTXDI_PackedDIReservoir_MShift);
    if (stored.lightData == 0u)
        return stored;
    int now = RAB_TranslateLightIndex(stored.lightData & RTXDI_DIReservoir_LightIndexMask, false);
    stored.lightData = now < 0 ? 0u : uint(now) | RTXDI_DIReservoir_LightValidBit;
    if (now < 0)
        stored.weight = 0.0;
    return stored;
}

// ---------------------------------------------------------------- the bridge's surfaces ---

struct RAB_Surface
{
    float3 world;   // the scene's frame
    float depth;    // view depth in its frame, metres
    float3 normal;
    float bias;     // where its shadow rays start off it
    uint region;    // its place (`lamp_place`)
    uint other;
    uint channels;  // its instance's (`lamp_takes`)
    uint valid;
};

struct RAB_Material
{
    uint pad;
};

RAB_Surface RAB_EmptySurface()
{
    RAB_Surface s;
    s.world = float3(0.0);
    s.depth = 0.0;
    s.normal = float3(0.0, 1.0, 0.0);
    s.bias = 0.02;
    s.region = REGION_NONE;
    s.other = REGION_NONE;
    s.channels = 0u;
    s.valid = 0u;
    return s;
}

bool RAB_IsSurfaceValid(RAB_Surface s) { return s.valid != 0u; }
float3 RAB_GetSurfaceWorldPos(RAB_Surface s) { return s.world; }
float3 RAB_GetSurfaceNormal(RAB_Surface s) { return s.normal; }
float RAB_GetSurfaceLinearDepth(RAB_Surface s) { return s.depth; }

// No material test (`enableMaterialSimilarityTest` is off): every surface is alike.
RAB_Material RAB_GetMaterial(RAB_Surface s)
{
    RAB_Material m;
    m.pad = 0u;
    return m;
}

bool RAB_AreMaterialsSimilar(RAB_Material a, RAB_Material b) { return true; }

// This frame's clip coordinates of a point of the scene's frame, unjittered, and the last
// frame's.
float4 restir_clip(Frame* f, RestirFrame* r, float3 world)
{
    return mul(r->clip_from_relative, float4(world - f[0].camera_in_scene.xyz, 1.0));
}

// The pixel (fractional, its centre at .5) clip coordinates `clip` fall on.
float2 restir_pixel(float4 clip, uint width, uint height)
{
    float2 ndc = clip.xy / clip.w;
    return float2((ndc.x + 1.0) * 0.5 * float(width), (1.0 - ndc.y) * 0.5 * float(height));
}

// The surface stored at `pixel` this frame (`previous` false) or the last; the last's too while
// `g_restir_last_frame` is set, its depth then this frame's view of it, as the pixel's own is.
RAB_Surface RAB_GetGBufferSurface(int2 pixel, bool previous)
{
    bool last = previous || g_restir_last_frame;
    RestirFrame* r = restir_push.restir;
    RAB_Surface s = RAB_EmptySurface();
    if (any(pixel < 0) || pixel.x >= int(restir_push.width) || pixel.y >= int(restir_push.height))
        return s;
    if (last && r->history == 0u)
        return s;
    uint array = last ? 1u - r->current : r->current;
    uint i = array * r->surface_pitch + uint(pixel.y) * r->surface_width + uint(pixel.x);
    uint place = r->places[i];
    if (place == RESTIR_EMPTY)
        return s;
    uint4 stored = r->surfaces[i];
    s.world = asfloat(stored.xyz);
    s.normal = oct_decode(float2(float(stored.w & 0xFFFFu), float(stored.w >> 16)) / 65535.0 * 2.0 - 1.0);
    uint region = place & 0xFFFFu;
    uint other = place >> 16;
    s.region = region == RESTIR_NO_REGION ? REGION_NONE : region;
    s.other = other == RESTIR_NO_REGION ? REGION_NONE : other;
    s.channels = r->channels[i];
    Frame* f = restir_push.frame;
    float4 clip = restir_clip(f, r, s.world);
    s.depth = previous ? mul(r->previous_from_current, clip).w : clip.w;
    s.valid = 1u;
    return s;
}

// A neighbour of the last frame off the screen is left there, where it has no surface: held at the
// edge, the edge's pixels were taken many times over.
int2 RAB_ClampSamplePositionIntoView(int2 pixel, bool previous)
{
    if (g_restir_last_frame)
        return pixel;
    return clamp(pixel, int2(0), int2(int(restir_push.width) - 1, int(restir_push.height) - 1));
}

// ---------------------------------------------------------------- the bridge's lights ---

typedef Lamp RAB_LightInfo;

struct RAB_LightSample
{
    float3 position;      // on the lamp's sphere (a flat piece's rectangle), the scene's frame
    float solid_angle_pdf; // of its direction: over the cone the sphere fills, or the rectangle's
    float3 radiance;      // cd/m² per channel, let go at the lamp's reach; 0 where it does not light the surface
    float short_of;       // how far before `position` its shadow ray ends, besides the 2 cm (`RAB_GetConservativeVisibility`)
    bool shadowless;      // its lamp casts no shadow (`lamp_shadowless`): seen without a ray
};

RAB_LightInfo RAB_EmptyLightInfo()
{
    Lamp l;
    l.position_radius = float4(0.0);
    l.colour_reach = float4(0.0);
    l.regions_a = uint4(REGION_NONE);
    l.regions_b = uint4(REGION_NONE);
    l.beam = float4(0.0);
    l.beam_edge = float4(0.0);
    l.flags = uint4(0u);
    return l;
}

RAB_LightSample RAB_EmptyLightSample()
{
    RAB_LightSample s;
    s.position = float3(0.0);
    s.solid_angle_pdf = 0.0;
    s.radiance = float3(0.0);
    s.short_of = 0.0;
    s.shadowless = false;
    return s;
}

static const uint MAX_RESTIR_LAMPS = 512u; // `lamps::LAMP_CAPACITY`

// Lamp `index` of this frame, or of the frame before (`previous`) by its index then: the lamps
// do not move between frames, so the last frame's lamp is this frame's under its new index.
RAB_LightInfo RAB_LoadLightInfo(uint index, bool previous)
{
    Frame* f = restir_push.frame;
    RestirFrame* r = restir_push.restir;
    // A lamp the lists light (the nearer, #372) is none of ReSTIR's, this frame or the last: a
    // reservoir of the frame before keeps one that came nearer, and a neighbour of the last frame
    // could not have drawn one that was nearer then (counted as able, it took a lamp moving
    // past the nearest down to a share of its light, #372's review).
    if (previous && index < r->first_lamp)
        return RAB_EmptyLightInfo();
    // The spatial pass over the last frame (`restir_reuse`) asks for the lamp the pixel holds by
    // this frame's index, to say which neighbours could have drawn it: none of them, if ReSTIR did
    // not have it a frame ago. Counted as able, they took a lamp just come (switched on, or moving
    // past the nearest) down to a third of its light, back over a second or two.
    if (!previous && g_restir_last_frame)
    {
        uint then = index < MAX_RESTIR_LAMPS ? r->to_previous[index] : 0xFFFFFFFFu;
        if (then == 0xFFFFFFFFu || then < r->first_lamp)
            return RAB_EmptyLightInfo();
    }
    uint i = index;
    if (previous)
        i = index < MAX_RESTIR_LAMPS ? r->to_current[index] : 0xFFFFFFFFu;
    if (i >= f[0].lamp_count || i < r->first_lamp)
        return RAB_EmptyLightInfo();
    return f[0].lamps[i];
}

// The presampling is off: no compact copies.
RAB_LightInfo RAB_LoadCompactLightInfo(uint linear_index) { return RAB_EmptyLightInfo(); }
bool RAB_StoreCompactLightInfo(uint linear_index, RAB_LightInfo info) { return false; }

int RAB_TranslateLightIndex(uint index, bool current_to_previous)
{
    RestirFrame* r = restir_push.restir;
    if (index >= MAX_RESTIR_LAMPS)
        return -1;
    uint i = current_to_previous ? r->to_previous[index] : r->to_current[index];
    return i == 0xFFFFFFFFu ? -1 : int(i);
}

// Whether `lamp` lights a surface of place (`region`, `other`) and channels `channels` at height `y`:
// the place's light lists, the channels, and a house lamp's storey band (`lamp_weight_in`).
bool restir_lights(Lamp lamp, float y, uint region, uint other, uint channels)
{
    // Its storey as the light lists' (`lamp_in_storey`): down to its own floor (#428).
    return lamp_lights(lamp, region, other) && lamp_takes(lamp, channels)
        && lamp_in_storey(lamp, float3(0.0, y, 0.0), region);
}

// A point of flat lamp `lamp`'s rectangle (`lamp_rect_point`) by `uv`, uniform in area, seen from
// `surface` (#372): its density over solid angle is the distance squared over the rectangle's area
// and the cosine at the lamp, and its luminance the lamp's peak intensity over that area
// (Lambert's emitter), none behind the piece. Its light over the density is then the lamp's
// intensity by the two cosines over the distance squared, which over the rectangle sums to
// `lamp_rect_share`'s exact light. Taken as a sphere round the rectangle's middle (before #372),
// a flat lamp kept the light and shadows #369 and #370 corrected in the light lists.
RAB_LightSample restir_flat_sample(Lamp lamp, RAB_Surface surface, float2 uv)
{
    RAB_LightSample s = RAB_EmptyLightSample();
    s.shadowless = lamp_shadowless(lamp);
    float3 d = lamp.position_radius.xyz - surface.world;
    float reach = lamp.colour_reach.w;
    float dist2 = dot(d, d);
    if (dist2 >= reach * reach)
        return s;
    s.position = lamp.position_radius.xyz + lamp_rect_point(lamp, uv * 2.0 - 1.0);
    float3 to = s.position - surface.world;
    float to2 = dot(to, to);
    float facing = -dot(to, lamp.beam.xyz) / sqrt(max(to2, 1e-12));
    if (facing <= 0.0)
        return s;
    float area = 4.0 * lamp.beam_edge.z * lamp.beam_edge.w;
    s.solid_angle_pdf = to2 / (area * facing);
    if (!restir_lights(lamp, surface.world.y, surface.region, surface.other, surface.channels))
        return s;
    // Let go between 80 % and all of its reach from its middle, as the light lists let it go.
    float window = saturate(1.0 - pow(sqrt(dist2) / reach, 4.0));
    s.radiance = lamp.colour_reach.rgb / area * (window * window);
    return s;
}

// A point of tube `lamp` (#396) by `uv`, uniform along it, seen from `surface`: the tube as a ribbon
// as wide as it is (2r) facing the surface, its cosine there the sine from its axis, its luminance
// its peak intensity over the ribbon's area (2r × its length). Over the ribbon its light sums to
// the line's (`lamp_tube_share`). Its shadow ray ends its radius short of its line.
RAB_LightSample restir_tube_sample(Lamp lamp, RAB_Surface surface, float2 uv)
{
    RAB_LightSample s = RAB_EmptyLightSample();
    s.shadowless = lamp_shadowless(lamp);
    float3 d = lamp.position_radius.xyz - surface.world;
    float reach = lamp.colour_reach.w;
    float dist2 = dot(d, d);
    if (dist2 >= reach * reach)
        return s;
    float radius = max(lamp.position_radius.w, 1e-3);
    s.position = lamp.position_radius.xyz + lamp_tube_along(lamp, uv.x);
    float3 to = s.position - surface.world;
    float to2 = dot(to, to);
    float c = dot(to, lamp.beam.xyz) / sqrt(max(to2, 1e-12));
    float facing = sqrt(saturate(1.0 - c * c));
    if (facing <= 1e-4 || to2 <= radius * radius)
        return s;
    float area = 4.0 * radius * max(lamp.beam_edge.x, 1e-4);
    s.solid_angle_pdf = to2 / (area * facing);
    s.short_of = radius;
    if (!restir_lights(lamp, surface.world.y, surface.region, surface.other, surface.channels))
        return s;
    float window = lamp_tube_window(lamp, d);
    s.radiance = lamp.colour_reach.rgb / area * (window * window * lamp_wedge_at(lamp, surface.world));
    return s;
}

// A point of `lamp` seen from `surface`, by `uv`: of its sphere, uniform over the cone the sphere
// fills; of a flat piece's rectangle, uniform in area (`restir_flat_sample`); of a tube, uniform
// along it (`restir_tube_sample`).
RAB_LightSample RAB_SamplePolymorphicLight(RAB_LightInfo lamp, RAB_Surface surface, float2 uv)
{
    if (lamp_flat(lamp))
        return restir_flat_sample(lamp, surface, uv);
    if (lamp_tube(lamp))
        return restir_tube_sample(lamp, surface, uv);
    RAB_LightSample s = RAB_EmptyLightSample();
    s.shadowless = lamp_shadowless(lamp);
    float radius = lamp.position_radius.w;
    float3 d = lamp.position_radius.xyz - surface.world;
    float dist2 = dot(d, d);
    float reach = lamp.colour_reach.w;
    if (radius <= 0.0 || dist2 <= radius * radius * 1.0001 || dist2 >= reach * reach)
        return s;
    float dist = sqrt(dist2);
    float3 w = d / dist;
    float sin2 = radius * radius / dist2;
    float cos_max = sqrt(1.0 - sin2);
    // 1 − cos θmax without the cancellation of two numbers near 1.
    float cap = sin2 / (1.0 + cos_max);
    float cos_t = 1.0 - uv.x * cap;
    float sin_t = sqrt(max(0.0, 1.0 - cos_t * cos_t));
    float phi = 6.28318530718 * uv.y;
    float3 t;
    float3 b;
    lamp_disc_axes(w, t, b);
    float3 dir = (t * cos(phi) + b * sin(phi)) * sin_t + w * cos_t;
    // Where the direction enters the sphere.
    float along = dot(dir, d);
    float into = along - sqrt(max(radius * radius - (dist2 - along * along), 0.0));
    s.position = surface.world + dir * into;
    // Its ray ends where the sphere is nearest, as the light lists' do (`lamp_ray`): run on to a
    // point by the sphere's edge, it went into the fitting round the bulb (a lantern's frame and
    // glass) and met it, and the Bistro's night stood 8 % under the lists without the reuse.
    s.short_of = into - (dist - radius);
    s.solid_angle_pdf = 1.0 / (6.28318530718 * cap);
    if (!restir_lights(lamp, surface.world.y, surface.region, surface.other, surface.channels))
        return s;
    // A bulb of intensity I (cd) and radius r has the luminance I / (π r²); let go between 80 %
    // and all of its reach (`lamp_add`).
    float window = saturate(1.0 - pow(dist / reach, 4.0));
    s.radiance = lamp.colour_reach.rgb / (3.14159265359 * radius * radius) * (window * window * lamp_beam(lamp, w));
    return s;
}

void RAB_GetLightDirDistance(RAB_Surface surface, RAB_LightSample s, out float3 dir, out float dist)
{
    float3 to = s.position - surface.world;
    dist = length(to);
    dir = to / max(dist, 1e-6);
}

float RAB_LightSampleSolidAnglePdf(RAB_LightSample s) { return s.solid_angle_pdf; }
bool RAB_IsAnalyticLightSample(RAB_LightSample s) { return true; }

// The lamp's light on the surface over the sample's density: its illuminance there, in lux, if
// every sample were this one. Its luminance is the resampling's target.
float3 restir_light(RAB_LightSample s, RAB_Surface surface)
{
    if (s.solid_angle_pdf <= 0.0)
        return float3(0.0);
    float3 dir;
    float dist;
    RAB_GetLightDirDistance(surface, s, dir, dist);
    return s.radiance * (max(dot(surface.normal, dir), 0.0) / s.solid_angle_pdf);
}

float RAB_GetLightSampleTargetPdfForSurface(RAB_LightSample s, RAB_Surface surface)
{
    return dot(restir_light(s, surface), float3(0.2126, 0.7152, 0.0722));
}

// The lamps' light picks no candidate by BRDF and no environment: these are never asked for.
float RAB_GetLightTargetPdfForVolume(RAB_LightInfo light, float3 center, float radius) { return 0.0; }
float RAB_EvaluateLocalLightSourcePdf(uint index) { return 0.0; }
float RAB_SurfaceEvaluateBrdfPdf(RAB_Surface s, float3 dir) { return 0.0; }
bool RAB_SurfaceImportanceSampleBrdf(RAB_Surface s, inout RTXDI_RandomSamplerState rng, out float3 dir)
{
    dir = s.normal;
    return false;
}
bool RAB_TraceRayForLocalLight(float3 origin, float3 dir, float t_min, float t_max, out uint light_index, out float2 rand_xy)
{
    light_index = RTXDI_InvalidLightIndex;
    rand_xy = float2(0.0);
    return false;
}
float2 RAB_GetEnvironmentMapRandXYFromDir(float3 dir) { return float2(0.0); }
float RAB_EvaluateEnvironmentMapSamplingPdf(float3 dir) { return 0.0; }

// Whether the sample's light reaches the surface: one shadow ray, ending short of the bulb (where
// its sphere is nearest) or 2 cm short of a flat piece's rectangle; none to a lamp that casts no
// shadow (#386).
bool RAB_GetConservativeVisibility(RAB_Surface surface, RAB_LightSample s)
{
    Frame* f = restir_push.frame;
    if (f[0].tlas == 0 || s.shadowless)
        return true;
    RayDesc ray;
    ray.Origin = surface.world + surface.normal * surface.bias;
    float3 to = s.position - ray.Origin;
    float length_to = length(to);
    ray.Direction = to / max(length_to, 1e-6);
    ray.TMin = 0.0;
    ray.TMax = max(length_to - s.short_of - 0.02, 0.0);
    return !ray_blocked(f, ray);
}

// Whether a sample lights the pixel as the last frame saw it, for the temporal pass's `RayTraced`
// bias correction: from the pixel's own surface of this frame. The neighbours' rays, in the spatial
// pass, go through `RAB_GetConservativeVisibility`, 2 cm off their surfaces
// (`RAB_GetGBufferSurface` keeps no bias).
bool RAB_GetTemporalConservativeVisibility(RAB_Surface current, RAB_Surface previous, RAB_LightSample s)
{
    return RAB_GetConservativeVisibility(current, s);
}

#include "Rtxdi/DI/TemporalResampling.hlsli"
#include "Rtxdi/DI/SpatialResampling.hlsli"

// ---------------------------------------------------------------- the pass ---

// The pixel's reservoir `initial` with the last frame's: its own there (`motion` pixels away, and
// that much nearer), then its neighbours'. RTXDI's temporal pass, then its spatial pass over the
// last frame's surfaces and reservoirs in place of this frame's (`g_restir_last_frame`), so that
// both run in one dispatch and need no third array of reservoirs. RTXDI 3.1 had one pass for the
// two, which 3.2 took out; these two are in both.
//
// Both with visibility in their bias correction (`RayTraced`, #372): a shadow ray from each
// neighbour to the kept sample. Without it (`Basic`, pairwise MIS) a neighbour counted the lamps
// round a wall from it as its own, and over three neighbours the Bistro's night lost 40 % of its
// light.
//
// Left off, as the zeroed parameters leave them (#372):
// - The permutation: reusing the last frame's reservoir of a pixel up to 3 px away (for a
//   denoiser's sake) darkened the Bistro's night by 0.2 stops against the light lists with the
//   same lamps, whichever bias correction.
// - The naive discount: RTXDI skips a neighbour of two samples or fewer, and a reservoir starts
//   with one, so a pixel's history never grew past it; under `Basic` the skipped neighbour still
//   counted in the normalisation (the Cornell box's lit walls 0.892 of the lists' light, 0.995
//   without it).
// - 3.2's fallback, which takes the same pixel of the last frame whatever its surface.
RTXDI_DIReservoir restir_reuse(uint2 pixel, RAB_Surface surface, RTXDI_DIReservoir initial, inout RTXDI_RandomSamplerState rng, float3 motion, inout RAB_LightSample chosen)
{
    RestirFrame* r = restir_push.restir;
    // A place without lamps takes none of its neighbours'.
    if (initial.M <= 0.0)
        return initial;
    RTXDI_DITemporalResamplingParameters temporal = {};
    temporal.maxHistoryLength = r->reuse.max_history;
    temporal.biasCorrectionMode = RTXDI_BIAS_CORRECTION_RAY_TRACED;
    temporal.depthThreshold = r->reuse.depth_threshold;
    temporal.normalThreshold = r->reuse.normal_threshold;
    int2 found;
    RTXDI_DIReservoir state = RTXDI_DITemporalResampling(pixel, surface, initial, rng, r->runtime, r->reservoir_params, motion, 1u - r->current, temporal, found, chosen);
    RTXDI_DISpatialResamplingParameters spatial = {};
    spatial.numSamples = max(r->reuse.samples, 1u) - 1u;
    spatial.numDisocclusionBoostSamples = r->reuse.disocclusion_samples;
    // The pixel's own reservoir counts one; more, and the last frame's was found.
    spatial.targetHistoryLength = 2u;
    spatial.samplingRadius = r->reuse.radius;
    spatial.biasCorrectionMode = RTXDI_BIAS_CORRECTION_RAY_TRACED;
    spatial.depthThreshold = r->reuse.depth_threshold;
    spatial.normalThreshold = r->reuse.normal_threshold;
    uint2 before = uint2(int2(round(float2(pixel) + motion.xy)));
    g_restir_last_frame = true;
    state = RTXDI_DISpatialResampling(before, surface, state, rng, r->runtime, r->reservoir_params, 1u - r->current, spatial, chosen);
    g_restir_last_frame = false;
    return state;
}

// The pixel's initial reservoir: `candidates` (`column_candidates` from the grid's column, #386)
// points of the lamps of its place, one kept by its
// light (RIS), its shadow ray traced. Where the place has more lamps, each candidate a lamp picked
// uniformly; where it has no more, the lamps in turn, each its share of the candidates (#372): with
// one candidate a lamp, a room's single lamp (the Cornell box's) gave each pixel one point of it a
// frame, the reuse held a few points over a region, and its shadows showed their edges and a
// wall lit inside its block's shadow.
RTXDI_DIReservoir restir_initial(Frame* f, RestirFrame* r, LampPlace place, RAB_Surface surface, inout RTXDI_RandomSamplerState rng, out RAB_LightSample chosen)
{
    RTXDI_DIReservoir state = RTXDI_EmptyDIReservoir();
    chosen = RAB_EmptyLightSample();
    // The lamps past the nearest (#372): picked uniformly among them, whatever the place (a lamp
    // that does not light it gives none, `restir_lights`).
    if (r->first_lamp > 0u)
    {
        uint first = r->first_lamp;
        if (f[0].lamp_count <= first)
            return state;
        uint far = f[0].lamp_count - first;
        for (uint c = 0u; c < r->candidates; c++)
        {
            uint i = first + min(uint(RTXDI_GetNextRandom(rng) * float(far)), far - 1u);
            float2 uv = float2(RTXDI_GetNextRandom(rng), RTXDI_GetNextRandom(rng));
            RAB_LightSample s = RAB_SamplePolymorphicLight(f[0].lamps[i], surface, uv);
            float target = RAB_GetLightSampleTargetPdfForSurface(s, surface);
            if (RTXDI_StreamSample(state, i, uv, RTXDI_GetNextRandom(rng), target, float(far)))
                chosen = s;
        }
        RTXDI_FinalizeResampling(state, 1.0, float(r->candidates));
        state.M = 1.0;
        if (RTXDI_IsValidDIReservoir(state) && !RAB_GetConservativeVisibility(surface, chosen))
            RTXDI_StoreVisibilityInDIReservoir(state, float3(0.0), true);
        return state;
    }
    uint total = 0u;
    for (uint k = 0u; k < 3u; k++)
        total += place.runs.run[k].y - place.runs.run[k].x;
    if (total == 0u)
        return state;
    // From the grid's column (#386) every candidate is a lamp whose reach meets the pixel's 8 m
    // column, and fewer do: four of the column's lamps shimmered no more than sixteen of the
    // frame's every lamp (the private
    // district's bar and street at night, the Bistro's night) for 0.7–0.9 ms less.
    uint count = place.runs.run[0].x >= LAMP_COLUMN ? r->column_candidates : r->candidates;
    bool every = total <= count;
    for (uint c = 0u; c < count; c++)
    {
        // Entry `e` of the place's three runs, laid end to end; in turn, the entries before
        // `count % total` take one candidate more, and a candidate's density is its lamp's share.
        uint e = every ? c % total : min(uint(RTXDI_GetNextRandom(rng) * float(total)), total - 1u);
        float inverse_density = every ? float(count) / float(count / total + (e < count % total ? 1u : 0u)) : float(total);
        uint run = 0u;
        while (e >= place.runs.run[run].y - place.runs.run[run].x)
        {
            e -= place.runs.run[run].y - place.runs.run[run].x;
            run++;
        }
        uint i = lamp_at(f, place.runs, place.runs.run[run].x + e);
        float2 uv = float2(RTXDI_GetNextRandom(rng), RTXDI_GetNextRandom(rng));
        float target = 0.0;
        RAB_LightSample s = RAB_EmptyLightSample();
        // A lamp counted under the room is not again under the doorway's other room.
        if (lamp_counted(f, place.runs, run, i))
        {
            s = RAB_SamplePolymorphicLight(f[0].lamps[i], surface, uv);
            target = RAB_GetLightSampleTargetPdfForSurface(s, surface);
        }
        if (RTXDI_StreamSample(state, i, uv, RTXDI_GetNextRandom(rng), target, inverse_density))
            chosen = s;
    }
    RTXDI_FinalizeResampling(state, 1.0, float(count));
    state.M = 1.0;
    if (RTXDI_IsValidDIReservoir(state) && !RAB_GetConservativeVisibility(surface, chosen))
        RTXDI_StoreVisibilityInDIReservoir(state, float3(0.0), true);
    return state;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void lamp_restir_main(uint3 id : SV_DispatchThreadID)
{
    RestirPush p = restir_push;
    if (id.x >= p.width || id.y >= p.height)
        return;
    uint2 pixel = id.xy;
    Frame* f = p.frame;
    RestirFrame* r = p.restir;
    RWTexture2D<float4> light = g_storage_images_rgba16f[NonUniformResourceIndex(p.light_image)];
    RWTexture2D<float4> diffuse = g_storage_images_rgba16f[NonUniformResourceIndex(p.diffuse_image)];
    RWTexture2D<float4> specular = g_storage_images_rgba16f[NonUniformResourceIndex(p.specular_image)];
    RWTexture2D<float4> guide = g_storage_images_rgba16f[NonUniformResourceIndex(p.guide_image)];
    uint at = r->current * r->surface_pitch + pixel.y * r->surface_width + pixel.x;
    uint vis = g_sampled_images_u32[NonUniformResourceIndex(p.vis_image)].Load(int3(pixel, 0));
    if (vis == VISIBILITY_EMPTY || f[0].lamp_count == 0u)
    {
        r->places[at] = RESTIR_EMPTY;
        RTXDI_StoreDIReservoir(RTXDI_EmptyDIReservoir(), r->reservoir_params, pixel, r->current);
        light[pixel] = float4(0.0);
        diffuse[pixel] = float4(0.0, 0.0, 0.0, 1.0);
        specular[pixel] = float4(0.0, 0.0, 0.0, 1.0);
        guide[pixel] = float4(0.0, 1.0, 0.0, 1.0);
        return;
    }
    PixelSurface ps = pixel_surface(f, vis, pixel, p.width, p.height);
    float3 world = to_scene(f, ps.relative);
    LampPlace place = lamp_place(f, p.probes, world, ps.n, normalize(-ps.relative), ps.inst.channels);
    RAB_Surface surface;
    surface.world = world;
    surface.normal = ps.n;
    surface.bias = is_grass(vis) ? GRASS_SHADOW_BIAS : shadow_bias(f, ps.inst, ps.m);
    surface.region = place.region;
    surface.other = place.other;
    surface.channels = place.channels;
    surface.valid = 1u;
    float4 clip = restir_clip(f, r, world);
    surface.depth = clip.w;
    // This frame's surface, for the next frame's reuse.
    float2 packed = round(saturate(oct_encode(ps.n) * 0.5 + 0.5) * 65535.0);
    r->surfaces[at] = uint4(asuint(world), uint(packed.x) | (uint(packed.y) << 16));
    uint region = place.region == REGION_NONE ? RESTIR_NO_REGION : min(place.region, RESTIR_NO_REGION - 1u);
    uint other = place.other == REGION_NONE ? RESTIR_NO_REGION : min(place.other, RESTIR_NO_REGION - 1u);
    r->places[at] = region | (other << 16);
    r->channels[at] = place.channels;
    // The pixel's material as the resolve lights it (#372; `pixel_shading`, `standard_inputs`, the
    // lamps' inputs in `shade_pixel`): the diffuse light by its mapped normal, the highlight by its
    // lobe and reflectance, as the lists' lamps take them (D-086). Only where ReSTIR's light is
    // denoised (every lamp, or those past the nearest): the street lamps' (`outside_only`) is not.
    float3 shading_n = ps.n;
    float3 view = normalize(-ps.relative);
    float power = 1.0;
    float3 f0 = float3(0.04);
    float roughness = 1.0;
    if (r->outside_only == 0u)
    {
        PixelShading shading = pixel_shading(f, MATERIAL_CLASS_ANY, pixel, vis, float2(float(p.width), float(p.height)));
        shading.s.ao = -1.0;
        StandardInputs si = shading.mat.class_index == MATERIAL_CLASS_STANDARD ? standard_inputs(f, shading.mat, shading.s) : row_inputs(shading.mat, shading.s);
        shading_n = si.li.n;
        view = shading.s.view;
        power = si.li.power;
        f0 = si.li.reflectance;
        roughness = sqrt(sqrt(2.0 / (power + 2.0))); // RenderLayer::roughness_for_power, inverted
    }
    guide[pixel] = float4(shading_n, roughness);

    // The street lamps alone: their run of the light lists (the outside's region) for every
    // pixel, and none for a room's, which no street lamp lights (`lamp_lights`).
    LampPlace candidates = place;
    if (r->outside_only != 0u)
    {
        bool reached = place.region == REGION_NONE || place.region == REGION_OUTSIDE || place.other == REGION_OUTSIDE;
        if (!reached || f[0].lamp_lists == nullptr)
        {
            // No neighbour of the next frame's: an empty reservoir counts among the reuse's
            // neighbours but gives it nothing, which darkens the pixels it lit (#372).
            r->places[at] = RESTIR_EMPTY;
            RTXDI_StoreDIReservoir(RTXDI_EmptyDIReservoir(), r->reservoir_params, pixel, r->current);
            light[pixel] = float4(0.0);
            diffuse[pixel] = float4(0.0, 0.0, 0.0, 1.0);
            specular[pixel] = float4(0.0, 0.0, 0.0, 1.0);
            return;
        }
        candidates.runs.run[0] = lamp_run(f, REGION_OUTSIDE);
        candidates.runs.run[1] = uint2(0u, 0u);
        candidates.runs.run[2] = uint2(0u, 0u);
        candidates.runs.direct = false;
    }

    RTXDI_RandomSamplerState rng = RTXDI_InitRandomSampler(pixel, r->runtime.frameIndex, 1u);
    RAB_LightSample chosen;
    RTXDI_DIReservoir state = restir_initial(f, r, candidates, surface, rng, chosen);
    if (r->history != 0u)
    {
        // Where the pixel was a frame ago (TAA's reprojection), and how much nearer.
        float4 before = mul(r->previous_from_current, clip);
        float3 motion = float3(restir_pixel(before, p.width, p.height) - restir_pixel(clip, p.width, p.height), before.w - clip.w);
        // It can leave no sample: the temporal pass took the last frame's and found it hidden from
        // the pixel. That zero is part of the estimate, the frames that keep such a sample being
        // weighted up for it: the pixel's own sample in its place would add light at the shadows'
        // edges.
        state = restir_reuse(pixel, surface, state, rng, motion, chosen);
    }
    float3 lux = float3(0.0);
    float3 diffuse_lux = float3(0.0);
    float3 specular_lux = float3(0.0);
    float lamp = 0.0;
    float reach = 1.0;
    float specular_reach = 1.0;
    if (RTXDI_IsValidDIReservoir(state))
    {
        bool seen = RAB_GetConservativeVisibility(surface, chosen);
        lux = seen ? restir_light(chosen, surface) * RTXDI_GetDIReservoirInvPdf(state) : float3(0.0);
        // An occluded sample stays in its reservoir (#372): emptied, the reservoir kept its count and
        // gave its neighbours nothing for it, though its other candidates might have lit them, and
        // the reuse over three neighbours darkened the Bistro's night 6 %.
        RTXDI_StoreVisibilityInDIReservoir(state, seen ? float3(1.0) : float3(0.0), false);
        uint index = RTXDI_GetDIReservoirLightIndex(state);
        lamp = float(index + 1u);
        float3 dir;
        float dist;
        RAB_GetLightDirDistance(surface, chosen, dir, dist);
        if (seen && chosen.solid_angle_pdf > 0.0)
        {
            // The sample's light at normal incidence, lux, and by the shading normal its diffuse
            // light; its highlight as `lamp_add`'s, towards the lamp's middle with the lobe widened
            // by its size (towards the sampled point as well, the size counted twice: broader and
            // dimmer than the lists'), bounded as the light is, then over the surface's
            // directional albedo (the resolve multiplies it back, `lamps_at`).
            float3 normal_light = chosen.radiance / chosen.solid_angle_pdf * RTXDI_GetDIReservoirInvPdf(state);
            diffuse_lux = normal_light * saturate(dot(shading_n, dir));
            Lamp lamp = f[0].lamps[index];
            // A tube's from its point nearest the mirror ray (#396, `lamp_add`'s).
            float3 to_middle = lamp.position_radius.xyz - world
                + (lamp_tube(lamp) ? lamp_tube_point(lamp, world, reflect(-view, shading_n)) : float3(0.0));
            float middle = length(to_middle);
            float size = 0.5 * min(lamp.position_radius.w / max(middle, 1e-3), 1.0);
            float3 highlight = ggx_light(shading_n, view, to_middle / max(middle, 1e-6), ggx_alpha2(power, size * size), f0) * normal_light;
            // A tube's whole light at one point: the lobe's share of it (`lamp_tube_spread`).
            if (lamp_tube(lamp))
                highlight *= lamp_tube_spread(lamp, sqrt(ggx_alpha2(power, 0.0)), length(lamp.position_radius.xyz - world));
            specular_lux = min(highlight, float3(65000.0)) / restir_specular_albedo(f, f0, power, shading_n, view);
        }
        // The distance to the light's point, as NRD asks for direct light.
        reach = reblur_hit_distance(dist, clip.w, p.hit_distance.xyz);
        specular_reach = reblur_specular_hit_distance(dist, clip.w, p.hit_distance.xyz, roughness);
    }
    // A reservoir of no sample (a place without lamps) is no neighbour of the next frame's: the
    // reuse would count it and take nothing from it.
    if (state.M <= 0.0)
        r->places[at] = RESTIR_EMPTY;
    RTXDI_StoreDIReservoir(state, r->reservoir_params, pixel, r->current);
    // Half precision's largest value bounds it: a pixel by a bulb is lit by thousands of lux.
    lux = min(lux, float3(65000.0));
    light[pixel] = float4(lux, lamp);
    diffuse[pixel] = float4(linear_to_ycocg(min(diffuse_lux, float3(65000.0)) / RESTIR_DENOISE_SCALE), reach);
    // Half precision bounds the divided highlight too (0.02's albedo: 50 times the light's bound).
    specular[pixel] = float4(linear_to_ycocg(min(specular_lux / RESTIR_DENOISE_SCALE, float3(65000.0))), specular_reach);
}

// A distance as REBLUR's specular reads it (NRD's `REBLUR_FrontEnd_GetNormHitDist` for a roughness):
// over its normalisation, which grows towards `params.z` times as the lobe narrows.
float reblur_specular_hit_distance(float length, float view_z, float3 params, float roughness)
{
    float curve = (1.0 - exp2(-200.0 * roughness * roughness)) * sqrt(saturate(roughness));
    return saturate(length / ((params.x + abs(view_z) * params.y) * lerp(params.z, 1.0, curve)));
}

// The lamps past the nearest (#372, `--lamp-restir-near`): their diffuse light and highlight,
// denoised (or not, without NRD), packed into one image the resolve reads beside the lists' share:
// the diffuse light (rgb) and the highlight's luminance over the albedo (a), lux over
// RESTIR_DENOISE_SCALE.
struct RestirPackPush
{
    uint diffuse_image;  // sampled: the diffuse light in YCoCg (rgb)
    uint specular_image; // sampled: the highlight over the albedo in YCoCg (rgb)
    uint packed_image;   // storage (rgba16f)
    uint width;
    uint height;
    uint pad[3];
};

[[vk::push_constant]]
RestirPackPush restir_pack_push;

[shader("compute")]
[numthreads(8, 8, 1)]
void lamp_restir_pack_main(uint3 id : SV_DispatchThreadID)
{
    RestirPackPush p = restir_pack_push;
    if (id.x >= p.width || id.y >= p.height)
        return;
    float3 diffuse = ycocg_to_linear(g_sampled_images[NonUniformResourceIndex(p.diffuse_image)].Load(int3(id.xy, 0)).xyz);
    float3 specular = ycocg_to_linear(g_sampled_images[NonUniformResourceIndex(p.specular_image)].Load(int3(id.xy, 0)).xyz);
    RWTexture2D<float4> packed = g_storage_images_rgba16f[NonUniformResourceIndex(p.packed_image)];
    packed[id.xy] = float4(diffuse, dot(specular, float3(0.2126, 0.7152, 0.0722)));
}
