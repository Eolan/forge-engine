// Impostors drawn (D-075 step 4, #302): far trees as quads facing the camera, each showing its
// tree's baked atlases (crates/forge-render/src/impostor.rs), drawn after the resolve and before
// the sky's compose, over the scene's depth, into the colour and the motion targets. The
// resolve's own entries carry none of it (#349).
import bindless;
import noise;
import sh;
import probes;
import impostor_layout;
import brdf;
import shadow_rings;
import crowns;

static const float CELL_SIZE = 1024.0;
// The far shadow rays' world (`RAY_SHADOW_FAR` in meshlet.slang, D-075 step 3): the plants'
// opaque shadow proxies in their cards' stead.
static const uint RAY_SHADOW_FAR = 8;

// Must match GpuImpostor in impostor.rs.
struct Impostor
{
    int3 cell;           // its instance's culling sphere's middle, in the scene's cells: where
    uint kind;           // the culls measure its fade from; its atlases and fade
    float3 local;
    float scale;         // its instance's largest axis's scale
    float4 rotation;     // its instance's (a quaternion)
    float3 middle;       // from the culling sphere's middle to its baked sphere's, metres
    float cull_radius;   // its instance's culling sphere: its fade's crossing
    uint id;             // its instance's id: the same offset of its crossing as the culls'
    float ladder_px;     // the crossing before its meshes' fade (their ladder's), 0 for none
    float ladder_band;
    float fade_px;       // its fade's size on screen: its kind's, held to its ladder's
    float3 stretch;      // each axis's share of `scale` (at most 1): the baked sphere drawn as
    uint pad;            // its instance's ellipsoid (#380)
};

// Must match GpuKind in impostor.rs.
struct Kind
{
    uint albedo;      // sampled atlases, premultiplied by coverage, with mips: the base colour
    uint normal;      // and its coverage; the normal (× 0.5 + 0.5); its leaves' Fresnel weight
    uint fresnel;     // towards the frame's camera and the depth in radii (× 0.5 + 0.5)
    float fade_px;    // its shells' fade (`set_fade`): the size on screen (each instance's own is
                      // `Impostor::fade_px`) and the band
    float fade_band;
    float radius;     // the sphere its frames were baked around
    float reflectance; // its leaves' row's sheen (`GpuMaterial::sheen`): the share reflected head on,
    float specular;   // the highlight's weight and power
    float3 through;   // the share of the sun's light through the leaves (their row's `scatter`)
    float power;
    float3 tone_a;    // the leaves' row's two colours, which each instance mixes by its id: the
    float cover;      // bake drew their mean; how many times over its cover is taken (1: as baked)
    float3 tone_b;
    uint pad_b;
};

// The resolve's per-instance colour hash (`hash_color` in meshlet.slang).
float3 hash_color(uint n)
{
    n = n * 1664525u + 1013904223u;
    n ^= n >> 16;
    n *= 0x7feb352du;
    n ^= n >> 15;
    n *= 0x846ca68bu;
    n ^= n >> 16;
    return float3(n & 0xFF, (n >> 8) & 0xFF, (n >> 16) & 0xFF) / 255.0;
}

// How far the sun's shadow ray's start wanders round the leaves' point, a share of the crown's
// radius (each way).
static const float SHADOW_WANDER = 0.3;
// How far along its sun ray, in radii of its sphere, a leaf's point leaves its own crown's opaque
// stand-in behind: what the ray meets nearer is not counted. The bake's point is on the crown as
// the camera sees it, just inside the stand-in, and the wander moves the start further in: from
// there the stand-in's own far wall stopped about half the rays of leaves in full sun, and a far
// wood stood 7 to 12 levels darker than its meshes, its crowns flat (the owner, 2026-10-29: the
// impostors "replaced by meshes of another colour"; 2026-12-20: "they look flat"). The meshes'
// rays start on their surface, outside it. At 0.2 the far wood's red and green are within 3
// levels of the meshes' at 09:00, noon and 15:00 (0.35 and the sphere left whole: 3 to 4 over,
// the gaps between crowns too light); leaves deeper in, and the crown's far side, keep its shade.
// Without rays the sun's rings hold the stand-ins too, and the far wood stood 5 to 8 levels
// darker than its meshes: the rings are read that far towards the sun (within 2 levels).
static const float SHADOW_SKIP = 0.2;

// The light through a leaf (`leaf_transmission` in meshlet.slang).
static const float LEAF_DISTORTION = 0.3;
static const float LEAF_POWER = 4.0;

// Must match GpuImpostorFrame in impostor.rs.
struct Frame
{
    float4x4 view_proj;              // camera-relative → clip, jittered as the scene was drawn
    float4x4 previous_from_current;  // the previous frame's unjittered clip from this one's
    int3 camera_cell;
    uint noise_frame;                // the culls' crossing noise
    float3 camera_local;
    float light_scale;               // the resolve's: sun illuminance × exposure / π
    float3 sun_dir;                  // towards the sun
    float lod_k;                     // p11 × ½ × the render's height / the textures' LOD scale
    float3 sun_color;
    float znear;
    float3 camera_in_scene;          // the camera in the rays' frame
    uint cloud_shadow;               // the clouds' shadow map (sampled, r32f), or 0xFFFFFFFF: none
    float2 jitter;                   // this frame's, pixels
    float2 size;                     // the target's, pixels
    Impostor* instances;
    Kind* kinds;
    float4* sky;                     // the sky's irradiance (sh.slang), or null
    uint64_t tlas;                   // the scene's rays' structure, 0 for none
    float4 cloud_frame;              // the shadow map's first corner (world x, z), 1 / its span
    uint64_t tlas_movers;            // the movers' structure (#79), 0 for none
    ProbeField* probes;              // this frame's light probes, as the resolve's, or null
    RingSet* rings;                  // the sun's shadow rings (D-108), read where there is no structure; null: none
    float* crowns;                   // the crowns' volumes' spheres (D-114, crowns.slang), with
    uint64_t crowns_tlas;            // their structure: the sun's rays meet them; 0: the stand-ins.
                                     // Read only where a kind's `cover` is set (`crowns_of`).
    float4* lights;                  // each tree's probes' light (`impostor_light_main`): two a tree,
                                     // for a normal up and one down; null: no probes, the open sky's
    uint count;                      // the trees
    uint pad_end;
};

struct Push
{
    Frame* frame;
};

[[vk::push_constant]]
Push push;

struct Varyings
{
    float4 position : SV_Position;
    float3 ray : RAY;                       // the quad's point from the camera (the quad stands at the
                                            // sphere's front, so no written depth is nearer)
    nointerpolation float3 eye : EYE;       // towards the eye, the baked mesh's frame
    nointerpolation float3 centre : CENTRE; // the baked sphere's middle from the camera
    nointerpolation uint instance : INSTANCE;
    nointerpolation float crossing : CROSSING;
    nointerpolation uint overlapping : OVERLAPPING; // 1: its ladder's crossing still runs (#363)
    nointerpolation float3 shade_up : SHADE_UP;     // the probes' sky light over the open sky's
    nointerpolation float3 shade_down : SHADE_DOWN; // for normals up and down (1: no probes)
};

// The culls' per-instance hash (`hash_unit` in meshlet.slang).
float hash_unit(uint n)
{
    n ^= n >> 16;
    n *= 0x7feb352du;
    n ^= n >> 15;
    n *= 0x846ca68bu;
    n ^= n >> 16;
    return float(n >> 8) * (1.0 / 16777216.0);
}

float3 rotate(float4 q, float3 v)
{
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// How far a crossing at `size` pixels across, over `band`, is done at `px` (`ladder_crossing`).
float crossed(float px, float size, float band)
{
    band = max(band, 1e-3);
    return saturate((1.0 + band - px / size) / (2.0 * band));
}

// Whether a sphere at `c` (from the camera) of radius `r` can be on screen: outside none of the
// view's four sides (the planes of `view_proj`'s rows: x and y within ±w).
bool sphere_on_screen(float4x4 view_proj, float3 c, float r)
{
    float4 at = float4(c, 1.0);
    bool on = true;
    for (uint k = 0; k < 4; k++)
    {
        float4 plane = view_proj[3] + (k < 2 ? view_proj[0] : view_proj[1]) * ((k & 1u) == 0u ? 1.0 : -1.0);
        on = on && dot(plane, at) >= -r * length(plane.xyz);
    }
    return on;
}

static const uint2 CORNERS[6] = { uint2(0, 0), uint2(1, 0), uint2(0, 1), uint2(0, 1), uint2(1, 0), uint2(1, 1) };

// A tree this frame: where its sphere's middle is from the camera, the direction towards the eye,
// its radius, how far its meshes' crossing is done, whether the crossing before still runs, and
// whether its impostor is drawn at all.
struct Placed
{
    float3 rel;
    float3 eye;
    float radius;
    float crossing;
    bool overlapping;
    bool drawn;
};

Placed place(Frame* f, Impostor imp, Kind kind)
{
    Placed p;
    float3 measured = float3(imp.cell - f[0].camera_cell) * CELL_SIZE + (imp.local - f[0].camera_local);
    float dist = max(length(measured), f[0].znear);
    p.rel = measured + imp.middle;
    p.eye = -p.rel / max(length(p.rel), 1e-6);
    // Its meshes' fade as the culls measure it (`ladder_crossing`): the impostor shows where they
    // no longer do. While the crossing before it (the cards to the shells) still runs, the fade
    // runs on its own band beside it and the pixels part by a noise of their own
    // (`ladder_fade_after` in meshlet.slang): the bands overlap without a jump (#363).
    float px = 2.0 * imp.cull_radius * f[0].lod_k / dist * (0.85 + 0.3 * hash_unit(imp.id));
    p.crossing = crossed(px, imp.fade_px, kind.fade_band);
    p.overlapping = imp.ladder_px > 0.0 && crossed(px, imp.ladder_px, imp.ladder_band) < 1.0;
    p.radius = kind.radius * imp.scale;
    // Not crossed at all, or the camera too near its sphere: off screen, nothing drawn.
    p.drawn = p.crossing > 0.0 && length(p.rel) > 2.0 * p.radius;
    return p;
}

// The probes' sky light for each tree, once a tree, before the draw (#450): as the resolve lights
// the cards and shells, the probes' irradiance over the open sky's for a normal up and one down,
// at its sphere's front (an outside point, `probe_irradiance_hit`). A far crown is smaller than
// the probes' spacing there (16 to 32 m): looked up for each pixel, they cost the pass 0.17 ms
// more. Only for a tree whose impostor is drawn and whose quad can be on screen (its sphere of
// twice the radius holds the quad); the others' are left as they were and never read.
// Looked up in the vertex shader, at each of the six vertices of every tree crossed, on screen or
// behind the camera, the lookups were 0.37 ms of the pass's 0.65 on the village's main street
// and 0.10 of 1.04 from the air. At each triangle's first vertex alone, for trees on screen,
// 0.56 and 0.99: a vertex that skips a lookup still waits for those of its batch that do not.
[shader("compute")]
[numthreads(64, 1, 1)]
void impostor_light_main(uint3 id : SV_DispatchThreadID)
{
    Frame* f = push.frame;
    if (id.x >= f[0].count)
        return;
    Impostor imp = f[0].instances[id.x];
    Placed p = place(f, imp, f[0].kinds[imp.kind]);
    if (!p.drawn || !sphere_on_screen(f[0].view_proj, p.rel, 2.0 * p.radius))
        return;
    float3 at = f[0].camera_in_scene + p.rel + p.eye * p.radius;
    float3 up_n = float3(0.0, 1.0, 0.0);
    float3 open_up = sh_irradiance(f[0].sky, up_n);
    float3 open_down = sh_irradiance(f[0].sky, -up_n);
    f[0].lights[id.x * 2] = float4(probe_irradiance_hit(f[0].probes, at, up_n, p.eye, open_up, true) / max(open_up, 1e-4), 0.0);
    f[0].lights[id.x * 2 + 1] = float4(probe_irradiance_hit(f[0].probes, at, -up_n, p.eye, open_down, true) / max(open_down, 1e-4), 0.0);
}

[shader("vertex")]
Varyings impostor_vertex_main(uint vertex : SV_VertexID, uint instance : SV_InstanceID)
{
    Frame* f = push.frame;
    Impostor imp = f[0].instances[instance];
    Kind kind = f[0].kinds[imp.kind];
    Placed p = place(f, imp, kind);
    float3 right;
    float3 up;
    frame_axes(p.eye, right, up);
    float2 corner = float2(CORNERS[vertex % 6]) * 2.0 - 1.0;
    // The quad at the front of the sphere, facing the camera: every point of the sphere lies
    // behind it, so the depth the pixels write is never nearer than the quad's and the depth test
    // can reject hidden pixels before their shading (`SV_DepthLessEqual`, reversed-Z).
    float3 corner_at = p.rel + p.eye * p.radius + (right * corner.x + up * corner.y) * p.radius;
    float4 back = float4(-imp.rotation.xyz, imp.rotation.w);
    Varyings o;
    o.position = p.drawn ? mul(f[0].view_proj, float4(corner_at, 1.0)) : float4(2.0, 2.0, 2.0, 1.0);
    o.ray = corner_at;
    o.eye = normalize(rotate(back, p.eye) / imp.stretch);
    o.centre = p.rel;
    o.instance = instance;
    o.crossing = p.crossing;
    o.overlapping = p.overlapping ? 1u : 0u;
    // The tree's probes' sky light (`impostor_light_main`); without probes, the open sky's.
    o.shade_up = float3(1.0);
    o.shade_down = float3(1.0);
    if (p.drawn && f[0].lights != nullptr)
    {
        o.shade_up = f[0].lights[instance * 2].rgb;
        o.shade_down = f[0].lights[instance * 2 + 1].rgb;
    }
    return o;
}

// The three frames around the view (`frames_around`): where the quad's point falls in each atlas
// and its gradients (taken before any pixel of the quad is discarded), its weight (none outside
// the frame's picture), the point on the frame's plane and the frame's direction.
struct Views
{
    float2 atlas[3];
    float2 dx[3];
    float2 dy[3];
    float weight[3];
    float3 plane[3];
    float3 direction[3];
};

Views views_of(Kind kind, float3 eye, float3 local)
{
    float2 frames[3];
    float weights[3];
    frames_around(eye, frames, weights);
    Views w;
    for (uint k = 0; k < 3; k++)
    {
        float3 direction = frame_direction(frames[k]);
        float3 right;
        float3 up;
        frame_axes(direction, right, up);
        // The point seen along the frame's own direction: its picture's x right, y down.
        float2 xy = float2(dot(local, right), dot(local, up));
        float2 uv = float2(xy.x, -xy.y) / (2.0 * kind.radius) + 0.5;
        w.weight[k] = all(uv >= 0.0) && all(uv <= 1.0) ? weights[k] : 0.0;
        w.atlas[k] = (frames[k] + clamp(uv, 0.0, 1.0)) / float(FRAMES);
        w.dx[k] = ddx(w.atlas[k]);
        w.dy[k] = ddy(w.atlas[k]);
        w.plane[k] = right * xy.x + up * xy.y;
        w.direction[k] = direction;
    }
    return w;
}

// The frames' base colour and its coverage, blended (premultiplied by the coverage).
float4 blended_albedo(Kind kind, Views w, out float coverage[3])
{
    float4 albedo = float4(0.0);
    for (uint k = 0; k < 3; k++)
    {
        float4 a = sample_image_grad(kind.albedo, SAMPLER_LINEAR_CLAMP, w.atlas[k], w.dx[k], w.dy[k]);
        coverage[k] = a.a;
        albedo += w.weight[k] * a;
    }
    return albedo;
}

// The frames' normal, the point seen (moved along each frame's direction by its depth) and its
// leaves' Fresnel weight, blended and premultiplied by the coverage.
void blend_rest(Kind kind, Views w, float coverage[3], out float3 normal, out float3 point, out float schlick)
{
    normal = float3(0.0);
    point = float3(0.0);
    schlick = 0.0;
    for (uint k = 0; k < 3; k++)
    {
        normal += w.weight[k] * sample_image_grad(kind.normal, SAMPLER_LINEAR_CLAMP, w.atlas[k], w.dx[k], w.dy[k]).rgb;
        float2 o = sample_image_grad(kind.fresnel, SAMPLER_LINEAR_CLAMP, w.atlas[k], w.dx[k], w.dy[k]).rg;
        schlick += w.weight[k] * o.x;
        point += w.weight[k] * (w.plane[k] * coverage[k] + w.direction[k] * ((o.y * 2.0 - 1.0) * kind.radius));
    }
}

// Whether the sun is hidden from `relative` (to the camera): one ray into the far shadows' world
// (D-075 step 3: the plants' opaque proxies, the plant's own among them, every other instance
// opaque), as the far cards' shadow rays meet it, then into the movers' as the resolve's rays do
// (`ray_blocked_except` in meshlet.slang): a plane or a ship passing over shades the far woods as
// it shades the near trees (the owner, 2026-10-25).
bool blocked_in(uint64_t tlas, RayDesc ray, uint world)
{
    if (tlas == 0)
        return false;
    RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH | RAY_FLAG_SKIP_CLOSEST_HIT_SHADER | RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(RaytracingAccelerationStructure(tlas), RAY_FLAG_NONE, world, ray);
    q.Proceed();
    return q.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
}

// Whether the crowns' structure stops the ray (D-114, `crowns_block` in meshlet.slang): a plant's
// wood, or a sphere of its crown's leaves, taken at random by the ray's chord through it
// (`crown_taken`, by `noise`).
bool crowns_block(Frame* f, uint64_t tlas, RayDesc ray, float noise)
{
    RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH | RAY_FLAG_SKIP_CLOSEST_HIT_SHADER | RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(RaytracingAccelerationStructure(tlas), RAY_FLAG_NONE, 0xFF, ray);
    while (q.Proceed())
    {
        float entered;
        if (q.CandidateType() == CANDIDATE_PROCEDURAL_PRIMITIVE
            && crown_taken(f[0].crowns, q.CandidateInstanceID(), q.CandidatePrimitiveIndex(), q.CandidateObjectRayOrigin(), q.CandidateObjectRayDirection(), q.RayTMin(), q.CommittedRayT(), noise, entered))
            q.CommitProceduralPrimitiveHit(entered);
    }
    return q.CommittedStatus() != COMMITTED_NOTHING;
}

// The crowns' structure the sun's rays meet, 0 for the stand-ins. The shaders compile at run time
// from the checkout, so a build made before the frame held the crowns can meet this file: it
// wrote no `cover` (0 where the table's padding was) and its frame ends before these fields.
// Nothing past the old frame is read for it; without this its rays took a stray address and the
// device was lost.
uint64_t crowns_of(Frame* f, Kind kind)
{
    return kind.cover > 0.0 ? f[0].crowns_tlas : 0;
}

// The share of the sun `relative` sees: the far shadows' world and the movers' where the entry
// traces (`RAYS`) and the scene has a structure, else the sun's shadow rings (D-108 step 5).
// `crowns`: `crowns_of`. `skip`: metres of the ray's start in which the plants' stand-ins are not
// met (`SHADOW_SKIP`).
float sun_seen<let RAYS : int>(Frame* f, float3 relative, float3 sun, float turn, uint64_t crowns, float skip)
{
    // The rings hold the stand-ins too: read `skip` towards the sun, past the leaf's own.
    if (RAYS == 0 || f[0].tlas == 0)
        return ring_sun(f[0].rings, relative + sun * skip, turn);
    return sun_blocked(f, relative, sun, turn, crowns, skip) ? 0.0 : 1.0;
}

bool sun_blocked(Frame* f, float3 relative, float3 sun, float noise, uint64_t crowns, float skip)
{
    RayDesc ray;
    ray.Origin = f[0].camera_in_scene + relative + sun * 0.02;
    ray.Direction = sun;
    ray.TMin = 0.0;
    ray.TMax = 1e5;
    // Open crowns (D-115: leaves as shoots): the far shadows' world without the plants' opaque
    // stand-ins, then the crowns as volumes of leaves, each taken at random by the ray's chord
    // through it, as the far shadow rays meet them (D-114). Behind its own stand-in a crown's
    // leaves stood in their own shade, and a far wood read dark beside its shoots.
    // The crowns first: in a wood they stop most rays, and the scene's structure is then not
    // traced.
    if (crowns != 0)
        return crowns_block(f, crowns, ray, noise) || blocked_in(f[0].tlas, ray, RAY_SHADOW_FAR_CROWNS) || blocked_in(f[0].tlas_movers, ray, RAY_SHADOW_FAR);
    // The movers from the start; the scene past the leaf's own stand-in (`SHADOW_SKIP`).
    if (blocked_in(f[0].tlas_movers, ray, RAY_SHADOW_FAR))
        return true;
    ray.TMin = skip;
    return blocked_in(f[0].tlas, ray, RAY_SHADOW_FAR);
}

// The sun's share through the clouds (#145) at `world` (the rays' frame), as the resolve takes it
// (`cloud_light` in meshlet.slang): the shadow map holds it for the ground, so a point `y` up
// reads it `y / sun.y` along the sun's foot. Without it the impostors stood in full sun under a
// cloud's shadow, lime green beside the shells and cards they take over from (the owner,
// 2026-10-25: trees "changing colour very strongly" while flying in). 1 without clouds, or off
// the map.
float cloud_light(Frame* f, float3 world, float3 sun)
{
    if (f[0].cloud_shadow == 0xFFFFFFFFu)
        return 1.0;
    float2 ground = world.xz - sun.xz * (world.y / max(sun.y, 0.05));
    float2 uv = (ground - f[0].cloud_frame.xy) * f[0].cloud_frame.z;
    if (any(uv < 0.0) || any(uv > 1.0))
        return 1.0;
    return sample_depth_level(f[0].cloud_shadow, SAMPLER_LINEAR_CLAMP, uv, 0.0);
}

struct Shaded
{
    float4 color;
    float2 motion;
    float depth;
};

// A pixel of an impostor: kept where the crossing's noise lets it (the complement of the
// shells') and where its coverage passes the frame's noise (thin edges dithered for DLAA). Its
// point is where the bake saw the surface: its depth is written there, and from there it is lit
// as the resolve lights a surface by the sun and the sky, the sun's shadow one ray from the
// point, moved along the view by the frame's noise so that DLAA averages the leaves' depths as
// SIGMA does the far cards' shadows; the camera's motion at that depth (`motion_at` in
// taa.slang).
Shaded shade<let RAYS : int>(Varyings v)
{
    Frame* f = push.frame;
    Impostor imp = f[0].instances[v.instance];
    Kind kind = f[0].kinds[imp.kind];
    uint2 pixel = uint2(v.position.xy);
    float2 noise = spatio_temporal_noise(pixel, f[0].noise_frame);
    // The cheap tests first: no early depth test here, as the pass writes its depth.
    // The point of the sphere's middle plane facing the camera that the pixel's ray crosses, from
    // the middle, in the baked mesh's frame.
    // Taken into that frame first, each axis by its own scale (#380): the plane faces the camera
    // there, and the ray crosses it where it crosses the stretched crown's.
    float4 back = float4(-imp.rotation.xyz, imp.rotation.w);
    float3 size = imp.scale * imp.stretch;
    float3 centre = rotate(back, v.centre) / size;
    float3 ray = rotate(back, v.ray) / size;
    float3 e = normalize(centre);
    float3 local = ray * (dot(centre, e) / dot(ray, e)) - centre;
    Views w = views_of(kind, v.eye, local);
    float parting = v.overlapping != 0 ? ladder_fade_noise(pixel, f[0].noise_frame) : noise.x;
    if (parting >= v.crossing)
        discard;
    float coverages[3];
    float4 albedo = blended_albedo(kind, w, coverages);
    // Its cover as drawn: as baked, each texel its true share of leaves, or taken `kind.cover`
    // times over. The frame draws a far crown of thin leaf cards fuller than its true cover (their
    // far mips round it up), and its impostor, true to the leaves, stood thin beside it (D-115).
    // (0, or 1: as baked. A table written before the field holds 0 there.)
    float kept = kind.cover == 1.0 || kind.cover <= 0.0 ? albedo.a : 1.0 - pow(saturate(1.0 - albedo.a), kind.cover);
    if (kept <= noise.y)
        discard;
    float3 normal;
    float3 point;
    float schlick;
    blend_rest(kind, w, coverages, normal, point, schlick);
    float coverage = max(albedo.a, 1e-4);
    // Its own instance's mix of its leaves' colours over the bake's (their mean), on the leaves
    // alone, told by their colour: the wood is not green (with the leaves' ratio, up to twice
    // their red, a trunk would turn pink).
    float3 baked = albedo.rgb / coverage;
    float3 mean = 0.5 * (kind.tone_a + kind.tone_b);
    float3 tone = lerp(kind.tone_a, kind.tone_b, hash_color(imp.id).x);
    float leafy = saturate(4.0 * (baked.g - max(baked.r, baked.b)) / max(baked.g, 1e-4));
    float3 base = baked * lerp(float3(1.0), tone / max(mean, 1e-4), leafy);
    // The leaves' average normal, as long as they agree: lit by it, the average of their light.
    // Out of the baked frame as a normal goes through a stretch (its inverse transpose), its
    // length kept: how far the leaves agree.
    float3 baked_normal = normal / coverage * 2.0 - 1.0;
    float3 bent = baked_normal / imp.stretch;
    float3 spread = rotate(imp.rotation, bent * (length(baked_normal) / max(length(bent), 1e-6)));
    float agree = min(length(spread), 1.0);
    float3 n = agree > 1e-4 ? spread / agree : float3(0.0, 1.0, 0.0);
    float3 seen = point / coverage;
    float3 relative = v.centre + rotate(imp.rotation, seen * size);
    float3 sun = normalize(f[0].sun_dir);
    float3 view = -normalize(relative);
    float ndl = dot(n, sun) * agree;
    // How much of the sun reaches the point, its own crown's proxy and the world's in the way.
    float shadow = 0.0;
    if (sun.y > 0.0)
    {
        // The ray's start wanders over a ball a third of the crown's radius across, by the
        // frame's noise: DLAA's history averages the frames into a soft shadow, as SIGMA blurs
        // the far cards' (one fixed ray lit or shaded each leaf outright: twice their contrast).
        float3 wander = float3(
            interleaved_gradient_noise(pixel, f[0].noise_frame, float2(23.0, 11.0)),
            interleaved_gradient_noise(pixel, f[0].noise_frame, float2(5.0, 37.0)),
            interleaved_gradient_noise(pixel, f[0].noise_frame, float2(41.0, 3.0))) - 0.5;
        shadow = sun_seen<RAYS>(f, relative + wander * (SHADOW_WANDER * kind.radius * imp.scale), sun, wander.x + 0.5, crowns_of(f, kind), SHADOW_SKIP * kind.radius * imp.scale);
        shadow *= cloud_light(f, f[0].camera_in_scene + relative, sun);
    }
    // The sky's light on leaves that agree that much: from their normal's, towards the mean of its
    // two sides; each dimmed as the probes found it for the tree, between down and up by the
    // normal. With the open sky's, the crowns in a wood's shade were 2 to 4 levels too bright
    // beside the cards and shells, and reflected 1.2 times their sky.
    float3 sky = float3(0.03);
    if (f[0].sky != nullptr)
    {
        float3 front = sh_irradiance(f[0].sky, n) * lerp(v.shade_down, v.shade_up, n.y * 0.5 + 0.5);
        float3 back = sh_irradiance(f[0].sky, -n) * lerp(v.shade_down, v.shade_up, 0.5 - n.y * 0.5);
        sky = lerp(0.5 * (front + back), front, agree);
    }
    // As `sun_light` lights a rough row: the diffuse part less what it reflects, the sun's
    // highlight, and the sky's light reflected (`sky_reflection`: a row this rough reflects the
    // irradiance), with the light through the leaves (`leaf_transmission`).
    // Its Fresnel term is its leaves' own, each leaf's averaged in the bake: the cards' leaves keep
    // their normals bent out from the crown's middle, so those at its edges and those seen through
    // its gaps face away and reflect the most. Taken at the leaves' averaged normal, it reflected
    // 0.6 of the cards' sky: their red and blue 3 to 5 levels low, the far woods greener than the
    // cards they take over from (the owner, 2026-10-25: "a lot of color changes in the distant
    // forest"). Undimmed, as the far cards' reflection is (the screen's occlusion is weak that
    // far), as their diffuse light is.
    // By the cards' model (D-086, brdf.slang): the sky's reflection by the split sum at the
    // leaves' mean n·v, from their baked mean of Schlick's (1 - n·v)^5; the sun's highlight by
    // GGX at the averaged normal.
    float roughness = sqrt(sqrt(2.0 / (kind.power + 2.0)));
    float3 f0 = float3(kind.reflectance);
    float nv = 1.0 - pow(saturate(schlick / coverage), 0.2);
    float3 fresnel = environment_specular(f0, roughness, nv, true);
    float3 reflected = fresnel;
    float3 highlight = ndl > 0.0 ? ggx_light(n, view, sun, 2.0 / (kind.power + 2.0), f0) * highlight_share(kind.specular) : float3(0.0);
    float3 l = normalize(sun + n * LEAF_DISTORTION);
    float lobe = pow(saturate(dot(view, -l)), LEAF_POWER);
    float3 sun_light = f[0].sun_color * shadow;
    float3 color = base * (max(ndl, 0.0) * sun_light + sky) * (1.0 - fresnel)
        + highlight * sun_light + reflected * sky + base * kind.through * sun_light * lobe;
    Shaded o;
    o.color = float4(color * f[0].light_scale, 1.0);
    float4 clip = mul(f[0].view_proj, float4(relative, 1.0));
    // Never nearer than the quad (the blend of three frames' points can stray past the sphere).
    o.depth = min(clip.z / max(clip.w, 1e-6), v.position.z);
    float2 uv = (v.position.xy - f[0].jitter) / f[0].size;
    float4 previous = mul(f[0].previous_from_current, float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, o.depth, 1.0));
    o.motion = previous.w > 1e-9
        ? float2(previous.x / previous.w * 0.5 + 0.5, 0.5 - previous.y / previous.w * 0.5) - uv
        : float2(4.0, 4.0);
    return o;
}

struct Out
{
    float4 color : SV_Target0;
    float2 motion : SV_Target1;
    float depth : SV_DepthLessEqual;
};

[shader("fragment")]
Out impostor_fragment_main(Varyings v)
{
    return fragment<1>(v);
}

// The same without ray queries (D-108 step 5): the sun from the rings.
[shader("fragment")]
Out impostor_fragment_rings_main(Varyings v)
{
    return fragment<0>(v);
}

Out fragment<let RAYS : int>(Varyings v)
{
    Shaded s = shade<RAYS>(v);
    Out o;
    o.color = s.color;
    o.motion = s.motion;
    o.depth = s.depth;
    return o;
}

struct ColorOut
{
    float4 color : SV_Target0;
    float depth : SV_DepthLessEqual;
};

// Without the motion target: the motion vectors pass, after this one, takes the impostors'
// motion from their depth as everything else's.
[shader("fragment")]
ColorOut impostor_color_main(Varyings v)
{
    return color<1>(v);
}

// The same without ray queries (D-108 step 5): the sun from the rings.
[shader("fragment")]
ColorOut impostor_color_rings_main(Varyings v)
{
    return color<0>(v);
}

ColorOut color<let RAYS : int>(Varyings v)
{
    Shaded s = shade<RAYS>(v);
    ColorOut o;
    o.color = s.color;
    o.depth = s.depth;
    return o;
}
