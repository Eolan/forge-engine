// The frame's two pyramids for the screen's reflections (D-108, step 3), a level at a time, each
// level half the one before it, rounded down. The nearest depth, which `screen_reflection` walks;
// and the colour the class passes left, whose levels the rough rows read.
import bindless;
import reflection_cubes;
import sh;

struct Push
{
    uint src_image;  // the pyramid's sampled index, or the frame's depth or colour for level 0
    uint src_level;  // the level it reads, or FROM_THE_FRAME
    uint dst_image;  // storage index of the level being written
    uint dst_width;
    uint dst_height;
    uint src_width;
    uint src_height;
    uint depth_image; // the colour's level 0: where nothing was drawn holds nothing to read
};

[[vk::push_constant]]
Push push;

static const uint FROM_THE_FRAME = 0xFFFFFFFFu;

// The texels of the level before that texel `id` stands for: two a side, and where the level
// before was odd, the last column and row take the one left over.
void children(uint2 id, out uint2 first, out uint2 last)
{
    first = id * 2u;
    last = uint2(id.x + 1u >= push.dst_width ? push.src_width - 1u : first.x + 1u,
                 id.y + 1u >= push.dst_height ? push.src_height - 1u : first.y + 1u);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void reflection_depth_main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= push.dst_width || id.y >= push.dst_height)
        return;
    RWTexture2D<float> out_level = g_storage_images_r32f[NonUniformResourceIndex(push.dst_image)];
    Texture2D<float> source = g_sampled_images_r[NonUniformResourceIndex(push.src_image)];
    if (push.src_level == FROM_THE_FRAME)
    {
        out_level[id.xy] = source.Load(int3(id.xy, 0));
        return;
    }
    uint2 first;
    uint2 last;
    children(id.xy, first, last);
    // Reversed-Z: the greatest is the nearest.
    float nearest = 0.0;
    for (uint y = first.y; y <= last.y; y++)
    {
        for (uint x = first.x; x <= last.x; x++)
            nearest = max(nearest, source.Load(int3(x, y, push.src_level)));
    }
    out_level[id.xy] = nearest;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void reflection_colour_main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= push.dst_width || id.y >= push.dst_height)
        return;
    RWTexture2D<float4> out_level = g_storage_images_rgba16f[NonUniformResourceIndex(push.dst_image)];
    Texture2D<float4> source = g_sampled_images[NonUniformResourceIndex(push.src_image)];
    if (push.src_level == FROM_THE_FRAME)
    {
        // The sky is drawn later: until then those pixels hold nothing. Alpha says how much of a
        // texel is there, and the levels carry the colour by it.
        // A pixel that is no number counts as nothing there: averaged up the levels, one would
        // spread to every texel over it.
        float3 colour = source.Load(int3(id.xy, 0)).rgb;
        bool number = !any(isnan(colour)) && !any(isinf(colour));
        float there = number && g_sampled_images_r[NonUniformResourceIndex(push.depth_image)].Load(int3(id.xy, 0)) > 0.0 ? 1.0 : 0.0;
        out_level[id.xy] = float4(number ? colour * there : float3(0.0), there);
        return;
    }
    uint2 first;
    uint2 last;
    children(id.xy, first, last);
    float4 sum = float4(0.0);
    uint count = 0u;
    for (uint y = first.y; y <= last.y; y++)
    {
        for (uint x = first.x; x <= last.x; x++)
        {
            sum += source.Load(int3(x, y, push.src_level));
            count += 1u;
        }
    }
    out_level[id.xy] = sum / float(count);
}


// ------------------------------------------------------------- a reflection cube's mips ---

struct CubePush
{
    uint src_image;
    uint dst_image;
    uint level;
    uint side;  // texels of the tile at this level
    uint2 tile;
    uint round; // the diffuse level's: how its light is settled (CUBE_ROUND_*, `CubeRound`)
    uint pad;
    CubeSet* cubes; // the diffuse level's: the frame's cubes, the tile's among them
    float4* sky;    // the diffuse level's: the sky's irradiance (sh.slang), to hold the sky an opening
                    // shows to its half-space's mean (#460); null: the sky as the cube's point sees it
};

[[vk::push_constant]]
CubePush cube_push;

// How a round's diffuse light is settled (`cube_diffuse_main`, `CubeRound`).
static const uint CUBE_ROUND_PLAIN = 0u;
static const uint CUBE_ROUND_BOUNCE = 1u;
static const uint CUBE_ROUND_SUMMED = 2u;
static const uint CUBE_ROUND_LATER = 3u;
// The most of its light a room is taken to keep at a bounce: past it the bounces' sum grows without
// end, and a measure a little high would flood the room.
static const float CUBE_MOST_GAIN = 0.85;
// The least a first bounce is of the light it was drawn under for a gain to be read from it: under
// it the two bounces are the half floats' rounding, and their ratio means nothing.
static const float CUBE_LEAST_BOUNCE = 1e-3;
// The most a later round's change is carried forward, times itself: a gain read too high would
// otherwise turn each round's correction into a larger one the other way.
static const float CUBE_MOST_CARRIED = 2.0;
// What the floor inside an opening must be of what comes in through the opening, as the cube sees
// both, for the sun's patch there to stand: a floor the sun reaches is as bright as what is
// outside or brighter, one it does not a tenth of it. A patch that does not stand is the room's
// floor as any other, in the cube's own light.
static const float CUBE_SUNLIT = 0.75;
// The most the sky an opening shows the cube's point is taken to be, over the mean of the sky and
// the ground on the opening's outer face (#460). Held at the mean itself, the village's living
// room lost 4 to 7 % of its wall's light by day, where it is the path tracer's or under it: the
// sky by the horizon, which a room's middle looks at through a window, is over the mean. At one
// and a half times it loses nothing at noon and 0.4 % at 15:00, and the glow round a sun 7.6
// degrees up, four times the mean and more, is cut to it.
static const float CUBE_SKY_MOST = 1.5;

float not_zero(float v)
{
    return v >= 0.0 ? 1.0 : -1.0;
}

float3 tile_direction(float2 p)
{
    float h = 1.0 - abs(p.x) - abs(p.y);
    float2 q = h >= 0.0 ? p : (1.0 - abs(p.yx)) * float2(not_zero(p.x), not_zero(p.y));
    return normalize(float3(q.x, h, q.y));
}

float2 tile_place(float3 d)
{
    float2 p = d.xz / (abs(d.x) + abs(d.y) + abs(d.z));
    if (d.y < 0.0)
        p = (1.0 - abs(p.yx)) * float2(not_zero(p.x), not_zero(p.y));
    return p * 0.5 + float2(0.5);
}

float radical_inverse(uint bits)
{
    bits = (bits << 16u) | (bits >> 16u);
    bits = ((bits & 0x55555555u) << 1u) | ((bits & 0xAAAAAAAAu) >> 1u);
    bits = ((bits & 0x33333333u) << 2u) | ((bits & 0xCCCCCCCCu) >> 2u);
    bits = ((bits & 0x0F0F0F0Fu) << 4u) | ((bits & 0xF0F0F0F0u) >> 4u);
    bits = ((bits & 0x00FF00FFu) << 8u) | ((bits & 0xFF00FF00u) >> 8u);
    return float(bits) * 2.3283064365386963e-10;
}

// Texel `id` of a level of a cube's tile from its level 0: the mirror direction's GGX lobe, its
// whole, at the level's roughness, the viewer along the normal; at the last level the diffuse light.
float3 cube_filtered(CubePush p, uint2 id, uint own, float3 eye, uint stands)
{
    float inset = 1.0 / float(p.side);
    float2 in_tile = (float2(id) + float2(0.5)) / float(p.side);
    float2 o = saturate((in_tile - float2(inset)) / (1.0 - 2.0 * inset));
    float3 n = tile_direction(o * 2.0 - float2(1.0));
    float3 up = abs(n.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
    float3 t = normalize(cross(up, n));
    float3 b = cross(n, t);
    float rough = CUBE_ROUGHEST * float(p.level) / CUBE_LAST_LEVEL;
    float a = rough * rough;
    float a2 = a * a;
    Texture2D<float4> source = g_sampled_images[NonUniformResourceIndex(p.src_image)];
    float source_inset = 1.0 / float(CUBE_TILE_TEXELS);
    // The diffuse light leaves out what the cube's standing patches hold (`stands`, #417: what
    // comes in through its openings, the sunlit floor inside them): each surface takes that from
    // the patch itself (`cube_portal_light`), and here it would count twice.
    bool lit_through = p.level == CUBE_DIFFUSE_LEVEL && stands != 0u;
    float3 sum = float3(0.0);
    float weight = 0.0;
    const uint samples = 96u;
    for (uint k = 0u; k < samples; k++)
    {
        float u = float(k) / float(samples);
        float v = radical_inverse(k);
        float phi = 6.2831853 * u;
        float3 l;
        float nl;
        if (p.level == CUBE_DIFFUSE_LEVEL)
        {
            // The diffuse light: the hemisphere over the normal, its cosine in the sampling.
            float r = sqrt(v);
            l = t * (cos(phi) * r) + b * (sin(phi) * r) + n * sqrt(max(1.0 - v, 0.0));
            nl = 1.0;
            if (lit_through && cube_through_portal(p.cubes, own, eye, l, stands))
            {
                weight += nl;
                continue;
            }
        }
        else
        {
            float cos2 = (1.0 - v) / (1.0 + (a2 - 1.0) * v);
            float cos_t = sqrt(cos2);
            float sin_t = sqrt(max(1.0 - cos2, 0.0));
            float3 h = t * (cos(phi) * sin_t) + b * (sin(phi) * sin_t) + n * cos_t;
            l = 2.0 * dot(n, h) * h - n;
            nl = dot(n, l);
            if (nl <= 0.0)
                continue;
        }
        float2 place = float2(source_inset) + tile_place(l) * (1.0 - 2.0 * source_inset);
        float2 uv = (float2(p.tile) + place) / float(CUBE_TILES);
        sum += source.SampleLevel(g_samplers[SAMPLER_LINEAR_CLAMP], uv, 0.0).rgb * nl;
        weight += nl;
    }
    return sum / max(weight, 1e-4);
}

// A level of a cube's tile but the last.
[shader("compute")]
[numthreads(8, 8, 1)]
void cube_prefilter_main(uint3 id : SV_DispatchThreadID)
{
    CubePush p = cube_push;
    if (id.x >= p.side || id.y >= p.side)
        return;
    uint2 texel = p.tile * p.side + id.xy;
    g_storage_images_rgba16f[NonUniformResourceIndex(p.dst_image)][texel] = float4(cube_filtered(p, id.xy, 0u, float3(0.0), 0u), 1.0);
}

static const uint CUBE_DIFFUSE_TEXELS = CUBE_DIFFUSE_SIDE * CUBE_DIFFUSE_SIDE;
// How many of a room's openings light it from where they are (`reflection_cubes::CUBE_STANDING`,
// #466); the others' light is in the cube's even light, as its point sees them.
static const uint CUBE_STANDING = 4u;
// What an opening that stood the round before counts for, against one that did not.
static const float CUBE_STAND_HOLD = 1.5;
groupshared float3 s_round[CUBE_DIFFUSE_TEXELS]; // the round's diffuse light as its faces give it
groupshared float4 s_under[CUBE_DIFFUSE_TEXELS]; // the light its faces were drawn under; a: a gain
groupshared float3 s_comes_in[CUBE_DIFFUSE_TEXELS]; // a quarter of a patch's light, by thread
groupshared float4 s_sky_in[CUBE_DIFFUSE_TEXELS];   // of that, the light of the points that show the sky; a: how many

// What cube `cube` sees at a quarter of its patch `k` from its own point `eye` (#417): cell `cell`
// of a grid over the patch, thirty-two points of it, from the tile's level 0. The four threads of a
// patch make its mean over 128 points: the frame and the bars of a window are in it, as much as
// they are of the opening, and the part of the sun's patch the sun does not reach. The grid is 8
// points by 16, the 16 along the patch's longer side: 16 by 8 over a tall window stood four
// texels apart up it and missed whole bands of what is outside (a room's light at noon came out a
// fifth low), and a blurred level let the wall round a small opening into its mean.
// In `sky_seen`, the light of those of its points that show the sky (a level 0 texel's alpha is 0
// where its face saw none of the scene, `cube_face_main`), and in its alpha how many they are.
float3 cube_comes_in(CubePush p, uint cube, float3 eye, uint k, uint cell, out float4 sky_seen)
{
    sky_seen = float4(0.0);
    float3 middle;
    float3 along;
    float3 up;
    float2 half;
    float3 lights;
    float depth;
    if (!cube_patch(p.cubes, cube, k, middle, along, up, half, lights, depth))
        return float3(0.0);
    Texture2D<float4> source = g_sampled_images[NonUniformResourceIndex(p.src_image)];
    float inset = 1.0 / float(CUBE_TILE_TEXELS);
    float3 sum = float3(0.0);
    for (uint s = 0u; s < 32u; s++)
    {
        // The point's place across the patch, -1 to 1 along each half side: two cells by two,
        // four points by eight in each, the eight along the longer side.
        float2 at = float2(cell % 2u, cell / 2u) + (float2(s % 4u, s / 4u) + float2(0.5)) * float2(0.25, 0.125) - float2(1.0);
        if (half.x > half.y)
            at = at.yx;
        float3 d = normalize(middle + along * (at.x * half.x) + up * (at.y * half.y) - eye);
        float2 place = float2(inset) + tile_place(d) * (1.0 - 2.0 * inset);
        float4 seen = source.SampleLevel(g_samplers[SAMPLER_LINEAR_CLAMP], (float2(p.tile) + place) / float(CUBE_TILES), 0.0);
        sum += seen.rgb;
        if (seen.a < 0.5)
            sky_seen += float4(seen.rgb, 1.0);
    }
    return sum;
}

// A cube's last level, its diffuse light, one workgroup a tile (#416). With nothing else to light
// its room, a cube's round is drawn under the diffuse light of the round before, a bounce a round:
// three rounds left a pale room, which keeps four fifths of its light at each bounce, at half
// its light. The rounds are a series, and it is summed here.
// - CUBE_ROUND_PLAIN: the light as the faces give it. A cube's first round, drawn under nothing of
//   its own: the light that comes in (the windows, the sun, the lamps). And every round of a cube
//   the probes light.
// - CUBE_ROUND_BOUNCE: drawn under the first round's light W, the faces give W + T(W), one bounce
//   more: kept as it is, the bounce's mean over the tile noted in the alpha of the tile's fourth
//   to sixth texels (the shading reads the colour alone).
// - CUBE_ROUND_SUMMED: drawn under that, the faces give a second bounce more. The room's gain k is
//   what the second bounce is of the first, per channel over the tile (the first bounce over the
//   light that came in reads low: that light comes from a few directions and the bounces' from
//   all), and the bounces to come are the series' sum: the second bounce times k / (1 - k) more.
//   The gain is kept in the alpha of the tile's first three texels.
// - CUBE_ROUND_LATER: drawn under a light that had settled, the faces give what has changed since
//   (the sun has turned, the room next door has its light) and one bounce of it: the tile's mean
//   change, summed through the gain kept (up to CUBE_MOST_CARRIED of it), goes on every texel. No
//   texel's own change is scaled up, so nothing grows from round to round.
[shader("compute")]
[numthreads(8, 8, 1)]
void cube_diffuse_main(uint3 id : SV_GroupThreadID)
{
    CubePush p = cube_push;
    uint2 texel = p.tile * CUBE_DIFFUSE_SIDE + id.xy;
    uint k = id.y * CUBE_DIFFUSE_SIDE + id.x;
    RWTexture2D<float4> level = g_storage_images_rgba16f[NonUniformResourceIndex(p.dst_image)];
    float4 under = level[texel];
    if (any(isnan(under)) || any(isinf(under)))
        under = float4(0.0);
    s_under[k] = under;
    // The light at the cube's patches (its openings, the sun's patches): patch `k % CUBE_PATCHES`'s,
    // a quarter of it by thread.
    uint own = 0u;
    float3 eye = float3(0.0);
    bool listed = false;
    if (p.cubes != nullptr)
    {
        for (uint i = 0u; i < p.cubes[0].total && !listed; i++)
        {
            Cube c = p.cubes[0].cubes[i];
            if (all(c.tile.xy == p.tile))
            {
                own = i;
                eye = c.center.xyz;
                listed = true;
            }
        }
    }
    float4 sky_seen = float4(0.0);
    float3 comes = float3(0.0);
    if (listed)
        comes = cube_comes_in(p, own, eye, k % CUBE_PATCHES, k / CUBE_PATCHES, sky_seen);
    s_comes_in[k] = comes;
    s_sky_in[k] = sky_seen;
    GroupMemoryBarrierWithGroupSync();
    // Each patch's light, and which of them stand: of the openings, those that bring the most
    // light (below); the sun's patch where the floor there is lit by the sun, as bright as what
    // comes in through its opening.
    float3 comes_in[CUBE_PATCHES];
    float brings[CUBE_PATCHES];
    uint stood = uint(max(s_under[CUBE_KEPT_STANDS].a, 0.0) + 0.5) | (uint(max(s_under[CUBE_KEPT_STANDS + 1u].a, 0.0) + 0.5) << 8u);
    uint stands = 0u;
    for (uint j = 0u; j < CUBE_PATCHES; j++)
    {
        brings[j] = -1.0;
        comes_in[j] = float3(0.0);
        for (uint i = j; i < CUBE_DIFFUSE_TEXELS; i += CUBE_PATCHES)
            comes_in[j] += s_comes_in[i];
        comes_in[j] /= 128.0;
        float what = listed ? p.cubes[0].patches[(own * CUBE_PATCHES + j) * 4u].w : 0.0;
        bool on = what > 0.0 && what < CUBE_PATCH_SUN;
        if (what == CUBE_PATCH_OUTDOORS && p.sky != nullptr)
        {
            // The sky through an opening that leads outdoors (#460). The cube's point sees one
            // part of it, and the opening's light is that part's on every side: looking straight
            // at the glow round a low sun through a window, it lit the window's reveal at four
            // times a path tracer's level, the room at twice, and yellow, where the surfaces by
            // the window look up at another sky. No surface takes more sky through the opening
            // than about the mean over the half-space it faces (the sky's irradiance on its
            // outer face, the ground's light in it, CUBE_SKY_MOST times): the part seen is held
            // to that, a channel at a time.
            float4 shown = float4(0.0);
            for (uint i = j; i < CUBE_DIFFUSE_TEXELS; i += CUBE_PATCHES)
                shown += s_sky_in[i];
            if (shown.w > 0.0)
            {
                float3 outward = -p.cubes[0].patches[(own * CUBE_PATCHES + j) * 4u + 3u].xyz;
                float3 seen = shown.rgb / shown.w;
                float3 most = CUBE_SKY_MOST * sh_irradiance(p.sky, outward);
                comes_in[j] -= (seen - min(seen, most)) * (shown.w / 128.0);
            }
        }
        if (what >= CUBE_PATCH_SUN)
        {
            uint opening = min(uint(what - CUBE_PATCH_SUN + 0.5), CUBE_PATCHES - 1u);
            on = dot(comes_in[j], float3(0.2126, 0.7152, 0.0722)) > CUBE_SUNLIT * dot(comes_in[opening], float3(0.2126, 0.7152, 0.0722));
        }
        if (what >= CUBE_PATCH_SUN)
        {
            if (on)
                stands |= 1u << j;
        }
        else if (on)
        {
            // An opening: the light it brings, what the cube sees through it times its area.
            float area = p.cubes[0].patches[(own * CUBE_PATCHES + j) * 4u + 1u].w * p.cubes[0].patches[(own * CUBE_PATCHES + j) * 4u + 2u].w;
            brings[j] = dot(max(comes_in[j], float3(0.0)), float3(0.2126, 0.7152, 0.0722)) * area * ((stood >> j & 1u) != 0u ? CUBE_STAND_HOLD : 1.0);
        }
    }
    // Of a room's openings, CUBE_STANDING stand (#466): those that bring the most light, as the
    // cube measures it this round. A room kept its four largest, and a hall's doorways are all of
    // one size: which four was the order they came in, and by night the hall of the village's
    // house was lit at half a path tracer's, the lit room's doorway not among them. By day the
    // doors that lead outdoors bring the most, by night the lit rooms' doorways. One that stood
    // the round before counts half as much again, so that two near equals do not swap.
    for (uint n = 0u; n < CUBE_STANDING; n++)
    {
        uint best = CUBE_PATCHES;
        float most = -1.0;
        for (uint j = 0u; j < CUBE_PATCHES; j++)
        {
            if (brings[j] > most && (stands >> j & 1u) == 0u)
            {
                most = brings[j];
                best = j;
            }
        }
        if (best == CUBE_PATCHES)
            break;
        stands |= 1u << best;
    }
    float3 round = cube_filtered(p, id.xy, own, eye, stands);
    s_round[k] = round;
    GroupMemoryBarrierWithGroupSync();
    float3 sum_round = float3(0.0);
    float3 sum_under = float3(0.0);
    for (uint i = 0u; i < CUBE_DIFFUSE_TEXELS; i++)
    {
        sum_round += s_round[i];
        sum_under += s_under[i].rgb;
    }
    float3 gain = float3(0.0);
    float3 noted = float3(0.0);
    float3 settled = round;
    float3 change = (sum_round - sum_under) / float(CUBE_DIFFUSE_TEXELS);
    if (p.round == CUBE_ROUND_BOUNCE)
    {
        noted = max(change, float3(0.0));
    }
    else if (p.round == CUBE_ROUND_SUMMED)
    {
        float3 first = float3(s_under[CUBE_KEPT_BOUNCE].a, s_under[CUBE_KEPT_BOUNCE + 1u].a, s_under[CUBE_KEPT_BOUNCE + 2u].a);
        float3 least = CUBE_LEAST_BOUNCE * sum_under / float(CUBE_DIFFUSE_TEXELS);
        gain = clamp(change / max(first, float3(1e-6)), float3(0.0), float3(CUBE_MOST_GAIN));
        gain = float3(first.x > least.x ? gain.x : 0.0, first.y > least.y ? gain.y : 0.0, first.z > least.z ? gain.z : 0.0);
        settled = round + (round - under.rgb) * gain / (1.0 - gain);
    }
    else if (p.round == CUBE_ROUND_LATER)
    {
        gain = clamp(float3(s_under[CUBE_KEPT_GAIN].a, s_under[CUBE_KEPT_GAIN + 1u].a, s_under[CUBE_KEPT_GAIN + 2u].a), float3(0.0), float3(CUBE_MOST_GAIN));
        settled = round + change * min(gain / (1.0 - gain), float3(CUBE_MOST_CARRIED));
    }
    // Between none and all the bounces the round's own light could ever have.
    settled = clamp(settled, float3(0.0), round / (1.0 - gain));
    // What the tile keeps with its light, in the alpha: the gain, the first bounce, and what comes
    // in through each opening (CUBE_KEPT_*).
    float kept = 0.0;
    if (k < CUBE_KEPT_BOUNCE)
        kept = gain[k - CUBE_KEPT_GAIN];
    else if (k < CUBE_KEPT_PORTAL)
        kept = noted[k - CUBE_KEPT_BOUNCE];
    else if (k < CUBE_KEPT_STANDS)
    {
        uint patch = (k - CUBE_KEPT_PORTAL) / 3u;
        kept = (stands >> patch & 1u) != 0u ? comes_in[patch][(k - CUBE_KEPT_PORTAL) % 3u] : 0.0;
    }
    else if (k == CUBE_KEPT_STANDS)
        kept = float(stands & 0xFFu);
    else if (k == CUBE_KEPT_STANDS + 1u)
        kept = float(stands >> 8u);
    level[texel] = float4(settled, kept);
}
