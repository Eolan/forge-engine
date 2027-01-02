// The light the city leaves a surface (D-108 step 6), at half resolution before the resolve: with
// no probes, a surface no room covers took the whole open sky, as if it stood alone in a field. Per
// pixel, a few directions round its normal, cosine-weighted, are marched against the heights seen
// from above (`heights.slang`). An open direction keeps the sky's light, which the sky's irradiance
// already holds; a blocked one brings what it met, lit once, in the sky's place: its sun from the
// rings, the open sky's light on its face, a guessed reflectance. Written as the share of the open
// sky's irradiance the surface takes (rgb, 1: all of it), and in alpha the share of the sky its
// mirror direction sees. One spatial pass and one temporal one, as the near light's.
//
// A direction that goes through a plant's crown (#418) keeps the share the crown lets pass and
// takes the crown's light for the rest: the lawn under a tree had the whole sky, since a plant
// stands in no column of the heights.
//
// What a blocked direction met is lit by the street's lamps too (D-122): by night a wall no lamp
// lights took the night sky's light alone, three to seven times under a path tracer's.
import bindless;
import heights;
import shadow_rings;
import sh;
import skyview;

// `Lamp` in meshlet.slang (lamps.rs, `GpuLamp`), as far as a street lamp's light needs it.
struct Lamp
{
    float4 position_radius; // xyz: its middle in the scene's frame; w: its radius, metres
    float4 colour_reach;    // rgb: its intensity per channel, candelas; w: its reach, metres
    uint4 regions_a;        // x: 0 (the outside's region) for a street lamp
    uint4 regions_b;
    float4 beam;            // xyz: its axis (zero: every way); w: the cosine within which a cone's light is whole
    float4 beam_edge;       // x: the cosine beyond which a cone's light is none; z: over 0 a flat piece, -1 a lantern (x, y its shares up and down), -2 or less a tube
    uint4 flags;
};

// `NearLamps` in meshlet.slang (lamps.rs, `GpuNearLamps`): the frame's lamps by columns round the camera.
struct NearLamps
{
    uint2* columns; // per column (first, count) in `indices`, rows of increasing z
    uint* indices;  // the frame's lamp indices, column after column
    float2 origin;  // the grid's corner (x, z), the scene frame
    float cell;     // a column's side, metres
    uint side;      // columns along x and along z
    uint count;     // the lamps gridded: the frame's lamps
    uint regions;
    uint pad1;
    uint pad2;
};

// Mirrors `GpuGather` in crates/forge-render/src/height_light.rs.
struct Gather
{
    float4x4 world_from_clip;       // this view's clip space to metres relative to its camera
    float4x4 previous_from_current; // this frame's clip space to the last's, unjittered
    float4 clip_w;                  // a relative point's view depth: dot(xyz, p) + w
    float4 offset;                  // xyz: from this view's camera to the one the heights and the rings were drawn for
    float4 sun_dir;                 // xyz: towards the key light; w: how far a direction is marched, metres
    float4 sun_color;               // rgb: the key light's; w: what a blocked direction's face reflects (`wall_sun` apart)
    float4 cloud_frame;             // the clouds' shadow map (#145, #422): its first corner less the heights' camera (x, z), 1 / the metres it spans, that camera's height in the scene
    HeightSet* heights;
    RingSet* rings;                 // or null: the sun unshadowed
    float4* sky;                    // the sky's irradiance and its table (`sh.slang`, `skyview.slang`)
    uint directions;                // per pixel
    uint steps;                     // per direction
    uint frame;                     // turns the noise
    uint reset;                     // 1: no history to read
    uint spacing;                   // half-resolution pixels between two marched ones, each way: 1 all, 2 one in four
    uint2 first;                    // the first marched pixel: it goes round with the frames
    float wall_sun;                 // what a wall a blocked direction met reflects of the sun's light (#474)
    // The panes' pass alone (`panes_main`, #465):
    float4* panes;                  // each pane's middle and its outward normal as given, two float4 (glass.rs, `pane_places`)
    float4* pane_rows;              // each pane's transform, three rows of a 3 x 4 matrix; all zero: hidden
    float4* pane_light;             // out, a float4 a pane: rgb the share of the open sky's irradiance its outer face takes, a the frames it is the mean of
    float4 pane_origin;             // xyz: where the heights' camera stands in the scene's frame, the panes'
    // The lamps (D-122):
    Lamp* lamps;                    // the frame's lamps, or null: none
    NearLamps* near_lamps;          // their grid by columns, or null: every lamp is looked at
    float4 lamp_origin;             // xyz: where the heights' camera stands in the scene's frame, the lamps'
    uint lamp_count;
    float lamp_units;               // a lux in the resolve's units
    // The colour of what a blocked direction sends back (#480): its red one, its luminance one.
    float bounce_green;
    float bounce_blue;              // under one: less blue than a grey sends back; both one: grey
    float ground_sun;               // what the ground and the roofs a blocked direction met reflect of the sun's light (D-126)
};

struct Push
{
    Gather* gather;
    uint depth_image;  // sampled: the view's depth
    uint z_image;      // sampled: this frame's view depth at half resolution
    uint last_z_image; // sampled: the last frame's
    uint input_image;  // sampled: the filter's input, or the temporal pass's
    uint last_image;   // sampled: the last frame's light
    uint output_image; // storage
    uint width;        // of the half-resolution images
    uint height;
    uint last_count_image; // sampled: how many frames the last frame's light holds (r)
    uint count_image;      // storage (rg16f): this frame's
    uint cloud_shadow;     // sampled (r32f): the sun's share through the clouds over the ground, or 0xFFFFFFFF: none
    uint pad;
};

[[vk::push_constant]]
Push push;

static const float PI = 3.14159265;
static const float SKY_Z = 1e6;
// The most frames a pixel's light is the average of: what stands still changes slowly, and a
// short average flickered (frames three apart differed on 12 % of a still view's pixels at ten).
static const float HISTORY_FRAMES = 64.0;
// The most a surface takes, in open skies: what a sunlit wall sends a shaded one.
static const float MOST_SHARE = 8.0;
// The most it takes of the lamps' light off what its directions met, in open skies, over that:
// by night the open sky is dark, and a front under a lamp takes hundreds of its light.
static const float MOST_LAMP_SHARE = 4096.0;

float noise_at(uint2 p, uint frame, float2 magic)
{
    float2 q = float2(p) + 5.588238 * float(frame % 64u);
    return frac(52.9829189 * frac(dot(q, magic)));
}

// The point of view depth `z` the half-resolution pixel centre `uv` shows, relative to the camera.
float3 position_at(Gather* g, float2 uv, float z)
{
    float4 q = mul(g[0].world_from_clip, float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0));
    float3 on_ray = q.xyz / q.w;
    return on_ray * (z / (dot(g[0].clip_w.xyz, on_ray) + g[0].clip_w.w));
}

// Half resolution: the nearest of the four pixels, as its view depth.
[shader("compute")]
[numthreads(8, 8, 1)]
void z_main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= push.width || id.y >= push.height)
        return;
    Gather* g = push.gather;
    Texture2D<float> depth = g_sampled_images_r[NonUniformResourceIndex(push.depth_image)];
    float nearest = 0.0;
    for (uint y = 0u; y < 2u; y++)
    {
        for (uint x = 0u; x < 2u; x++)
            nearest = max(nearest, depth.Load(int3(int2(id.xy * 2u) + int2(x, y), 0)));
    }
    float z = SKY_Z;
    if (nearest > 0.0)
    {
        float2 uv = (float2(id.xy) + float2(0.5)) / float2(push.width, push.height);
        float4 q = mul(g[0].world_from_clip, float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, nearest, 1.0));
        z = dot(g[0].clip_w.xyz, q.xyz / q.w) + g[0].clip_w.w;
    }
    g_storage_images_r32f[NonUniformResourceIndex(push.output_image)][id.xy] = z;
}

// The sky's light towards `d` as a surface takes it, in the resolve's units: what its irradiance
// holds of that direction.
float3 sky_towards(float4* sky, float3 d)
{
    float4 up_table = sky[SH_COEFFICIENTS];
    return sky_light_on_surfaces(sky, sky_view_luminance(uint(up_table.w + 0.5), up_table.xyz, sky[SH_COEFFICIENTS + 1].xyz, d) * PI);
}

// The sun's share through the clouds at `at` (relative to the heights' camera), as the resolve
// reads it for a pixel (`cloud_light` in meshlet.slang): the map holds it for the ground, so a
// point up reads it along the sun's foot. What a direction meets is lit by the sun under the
// clouds (#422): lit by the clear one, the shade kept a full sun's bounce where the direct light
// had fallen.
float cloud_light(Gather* g, float3 at)
{
    if (push.cloud_shadow == 0xFFFFFFFFu)
        return 1.0;
    float3 sun = g[0].sun_dir.xyz;
    float2 ground = at.xz - sun.xz * ((at.y + g[0].cloud_frame.w) / max(sun.y, 0.05));
    float2 uv = (ground - g[0].cloud_frame.xy) * g[0].cloud_frame.z;
    if (any(uv < 0.0) || any(uv > 1.0))
        return 1.0;
    return g_sampled_images_r[NonUniformResourceIndex(push.cloud_shadow)].SampleLevel(g_samplers[SAMPLER_LINEAR_CLAMP], uv, 0.0);
}

// The colour what a blocked direction met sends its light back in (#480): one for a grey, to the
// bit.
float3 bounce_colour(Gather* g)
{
    return float3(1.0, g[0].bounce_green, g[0].bounce_blue);
}

// What a blocked direction met sends back, lit once: its sun from the rings at that point, the
// open sky's light on its face, the reflectance a guess.
//
// A wall sends the sun's light on by a reflectance of its own (#474): the one guess also stands
// for how little of the sky a face sees, which a sunlit front has no part in (its sun comes from
// the rings). In a garden the shade's light is two thirds a sunlit front's.
//
// The ground and the roofs too (D-126, #493). The guess stood for two things there: what the
// ground sends back, and how little of the sky it sees. Raised towards a paving's own 0.58 it
// lifted the sky's part with the sun's, and a low sun's views went over as noon came right; at
// 0.3 a front over a pale paving took 0.7 of a path tracer's light at noon. With a figure of
// its own for the sun, the sky's part stays where it is: 0.58 times the half of the sky a face
// among houses and trees sees.
//
// And it comes back in the look's colour, not grey (#480, `bounce_colour`): plaster, lawns and
// paving send back less blue than red. Grey, the shade read the sky's blue (a house front's 26 %
// over a path tracer's), and the street cubes' colour laid over it to mend that (#420) was the
// colour of wherever the camera had last been.
float3 hit_light(Gather* g, HeightHit hit, float turn)
{
    float ndl = saturate(dot(hit.n, g[0].sun_dir.xyz));
    float lit = ndl > 0.0 ? ring_sun_taps(g[0].rings, hit.at, turn, 1u) * cloud_light(g, hit.at) : 0.0;
    float reflectance = g[0].sun_color.w;
    float sun_share = abs(hit.n.y) > 0.5 ? g[0].ground_sun : g[0].wall_sun;
    if (sun_share == reflectance)
        return bounce_colour(g) * (reflectance * (g[0].sun_color.rgb * (ndl * lit) + sh_irradiance(g[0].sky, hit.n)));
    return bounce_colour(g) * (sun_share * g[0].sun_color.rgb * (ndl * lit) + reflectance * sh_irradiance(g[0].sky, hit.n));
}

// One street lamp's unshadowed light on a face at `world` (the scene frame) looking `n`, lux a
// channel: `lamp_lux` in meshlet.slang for a lantern, a cone and a bare bulb. Nothing from a
// room's lamp (its light on the street comes through a window, which nothing here knows), from
// a flat piece or from a tube.
float3 street_lamp_lux(Lamp lamp, float3 world, float3 n)
{
    if (lamp.regions_a.x != 0u || lamp.beam_edge.z > 0.0 || lamp.beam_edge.z < -1.5)
        return float3(0.0);
    float3 d = lamp.position_radius.xyz - world;
    float dist2 = dot(d, d);
    float reach = lamp.colour_reach.w;
    if (dist2 >= reach * reach)
        return float3(0.0);
    float dist = sqrt(dist2);
    float3 dir = d / max(dist, 1e-6);
    float ndl = dot(n, dir);
    if (ndl <= 0.0)
        return float3(0.0);
    float window = saturate(1.0 - pow(dist / reach, 4.0));
    float beam = 1.0;
    if (any(lamp.beam.xyz != 0.0))
    {
        float c = dot(-dir, lamp.beam.xyz);
        beam = lamp.beam_edge.z < 0.0
            ? sqrt(saturate(1.0 - c * c)) + lamp.beam_edge.x * max(c, 0.0) + lamp.beam_edge.y * max(-c, 0.0)
            : smoothstep(lamp.beam_edge.x, lamp.beam.w, c);
    }
    float radius = lamp.position_radius.w;
    return lamp.colour_reach.rgb / max(dist2, radius * radius) * (ndl * window * window * beam);
}

// What a blocked direction met sends back of the street lamps' light (D-122), in the resolve's
// units: their unshadowed light on its face, times what the face reflects: the ground and the
// roofs their own figure, as of the sun's light (D-126: a lamp shines on them as the sun does,
// and the paving under it at the look's 0.3 left the walls no lamp reaches at 0.7 to 0.9 of a
// path tracer's), a wall the look's reflectance as before. The
// lamps of the face's column of their grid where it stands in it, else every lamp of the frame.
// By night the paving under a lamp and the fronts beside it are what lights the walls no lamp
// reaches: without it they kept the night sky's light, 0.019 cd/m2 where a path tracer has 0.077.
float3 hit_lamps(Gather* g, HeightHit hit)
{
    if (g[0].lamps == nullptr)
        return float3(0.0);
    float3 world = hit.at + g[0].lamp_origin.xyz;
    uint first = 0u;
    uint count = g[0].lamp_count;
    bool listed = false;
    NearLamps* near = g[0].near_lamps;
    if (near != nullptr && near[0].count == g[0].lamp_count)
    {
        float2 c = floor((world.xz - near[0].origin) / near[0].cell);
        if (all(c >= 0.0) && all(c < float(near[0].side)))
        {
            uint2 column = near[0].columns[uint(c.y) * near[0].side + uint(c.x)];
            first = column.x;
            count = column.y;
            listed = true;
        }
    }
    float3 sum = float3(0.0);
    for (uint e = 0u; e < count; e++)
    {
        uint i = listed ? near[0].indices[first + e] : e;
        sum += street_lamp_lux(g[0].lamps[i], world, hit.n);
    }
    float share = abs(hit.n.y) > 0.5 ? g[0].ground_sun : g[0].sun_color.w;
    return bounce_colour(g) * (sum * (g[0].lamp_units * share));
}

// How far over a crown's top its sun is read from the rings, metres: clear of its own leaves.
static const float CROWN_TOP_CLEAR = 0.5;

// The share of the open sky's light on a crown that leaves it towards what stands under or beside
// it, over the sun's (`crown_through`): the sun lights the leaves it meets first and shines through
// them; the sky's light under a crown is what the crown itself leaves of it.
static const float CROWN_SKY_SHARE = 0.35;

// What a crown the march went through sends back along it (#418): a share of the light on it, the
// sun's from the rings over its top. A crown is a volume: it takes the sun's light whole, however
// high the sun stands (a path's leaves from under a crown, 1 299 cd/m2 with the sun 48 degrees up
// and 1 146 at noon). Its colour is not known here: the street cubes' where they stand (#420).
float3 crown_light(Gather* g, HeightHit hit, float turn)
{
    float through = g[0].heights[0].crown_through;
    float lit = g[0].sun_dir.y > 0.0 ? ring_sun_taps(g[0].rings, hit.crown + float3(0.0, CROWN_TOP_CLEAR, 0.0), turn, 1u) * cloud_light(g, hit.crown) : 0.0;
    return through * (g[0].sun_color.rgb * lit + CROWN_SKY_SHARE * sh_irradiance(g[0].sky, float3(0.0, 1.0, 0.0)));
}

// What the direction `d` brings in the sky's place after its march, less the sky's light there:
// nothing where it stayed open and met no crown.
float3 change_along(Gather* g, HeightHit hit, float3 d, float turn, out float3 open_d, out float3 light)
{
    open_d = float3(0.0);
    light = float3(0.0);
    if (!hit.blocked && hit.through >= 1.0)
        return float3(0.0);
    open_d = sky_towards(g[0].sky, d);
    light = hit.blocked ? hit_light(g, hit, turn) : open_d;
    // What the crowns stopped: as #418 took them, the crown's own light in its place. Closed
    // (D-123), nothing: a path's leaves send 6 to 10 % of the light that lands in a tree's shade.
    if (hit.through < 1.0)
        light = lerp(hit.leafy ? crown_light(g, hit, turn) : float3(0.0), light, hit.through);
    return light - open_d;
}

float luminance(float3 c)
{
    return dot(c, float3(0.2126, 0.7152, 0.0722));
}

// One thread a marched pixel: every half-resolution pixel, or with a spacing of 2 one in four,
// which goes round with the frames (`Gather::first`); the filter spreads them and the history
// holds the rest.
[shader("compute")]
[numthreads(8, 8, 1)]
void trace_main(uint3 id : SV_DispatchThreadID)
{
    Gather* g = push.gather;
    uint2 pixel = id.xy * g[0].spacing + g[0].first;
    if (pixel.x >= push.width || pixel.y >= push.height)
        return;
    RWTexture2D<float4> result = g_storage_images_rgba16f[NonUniformResourceIndex(push.output_image)];
    Texture2D<float> zs = g_sampled_images_r[NonUniformResourceIndex(push.z_image)];
    int2 here = int2(pixel);
    int2 last = int2(push.width, push.height) - int2(1);
    float z = zs.Load(int3(here, 0));
    // The sky, and what no level holds: the open sky's light, as before.
    result[id.xy] = float4(1.0);
    if (z >= SKY_Z)
        return;
    float2 size = float2(push.width, push.height);
    float2 uv = (float2(pixel) + float2(0.5)) / size;
    float3 p = position_at(g, uv, z);
    // The normal from the depth, across the nearer neighbour each way.
    float3 left = position_at(g, uv - float2(1.0 / size.x, 0.0), zs.Load(int3(clamp(here - int2(1, 0), int2(0), last), 0))) - p;
    float3 right = position_at(g, uv + float2(1.0 / size.x, 0.0), zs.Load(int3(clamp(here + int2(1, 0), int2(0), last), 0))) - p;
    float3 up = position_at(g, uv - float2(0.0, 1.0 / size.y), zs.Load(int3(clamp(here - int2(0, 1), int2(0), last), 0))) - p;
    float3 down = position_at(g, uv + float2(0.0, 1.0 / size.y), zs.Load(int3(clamp(here + int2(0, 1), int2(0), last), 0))) - p;
    float3 across = dot(left, left) < dot(right, right) ? -left : right;
    float3 along = dot(up, up) < dot(down, down) ? -up : down;
    float3 n = cross(across, along);
    if (dot(n, n) < 1e-20)
        return;
    n = normalize(n);
    float3 v = normalize(-p);
    if (dot(n, v) < 0.0)
        n = -n;
    HeightSet* set = g[0].heights;
    float3 origin = p + g[0].offset.xyz;
    float top;
    float texel;
    if (!height_over(set, origin, 0u, top, texel))
        return;
    // Clear of its own column's texels.
    origin += n * (1.5 * texel);
    float reach = g[0].sun_dir.w;
    float3 open = sh_irradiance(g[0].sky, n);
    float3 tangent = normalize(abs(n.y) < 0.99 ? cross(float3(0.0, 1.0, 0.0), n) : cross(float3(1.0, 0.0, 0.0), n));
    float3 bitangent = cross(n, tangent);
    // With one pixel in four marched a frame, the noise changes when the round is over and
    // repeats after sixteen rounds: sixty-four frames, the history's own span. It repeated
    // after four (sixteen frames, which the history spans four times, so that a still view's
    // light stands still): a pixel then had four sets of directions for good, and a flat wall
    // in the shade showed them as blotches some ten pixels across, 1.75 % of its light where
    // the frame with rays has 0.43 % (#461). Sixteen sets leave 0.79 %, at the same cost a
    // frame, and a still view's frames differ as little as they did (0.17 % of its pixels by
    // more than two levels, three frames apart or fifteen). Thirty-two, with a history twice
    // as long, gain nothing more.
    uint cycle = g[0].spacing > 1u ? (g[0].frame >> 2u) & 15u : g[0].frame;
    float turn = noise_at(pixel, cycle, float2(0.06711056, 0.00583715));
    float ring = noise_at(pixel, cycle, float2(0.00583715, 0.06711056));
    float start = noise_at(pixel, cycle, float2(0.0331, 0.0719));
    uint count = max(g[0].directions, 1u);
    float3 change = float3(0.0);
    float3 lamps = float3(0.0);
    for (uint i = 0u; i < count; i++)
    {
        // Cosine-weighted round the normal: equal shares of the disc under the hemisphere.
        float u = (float(i) + ring) / float(count);
        float phi = 2.0 * PI * frac(turn + float(i) * 0.61803399);
        float r = sqrt(u);
        float3 d = normalize(tangent * (r * cos(phi)) + bitangent * (r * sin(phi)) + n * sqrt(max(1.0 - u, 0.0)));
        HeightHit hit = height_march(set, origin, d, reach, g[0].steps, frac(start + float(i) * 0.75487767));
        float3 open_d;
        float3 light;
        change += change_along(g, hit, d, turn, open_d, light);
        if (hit.blocked)
            lamps += hit_lamps(g, hit) * hit.through;
    }
    float3 share = (open + change / float(count)) / max(open, float3(1e-5));
    // The lamps' light off what the directions met (D-122), over the sun's and the sky's share,
    // which keeps its own bound.
    float3 lamp_share = min(lamps / float(count) / max(open, float3(1e-5)), float3(MOST_LAMP_SHARE));
    // The mirror direction, once: the share of the sky there that what it meets sends, at most 1.
    float mirror = 1.0;
    float3 mirrored = reflect(-v, n);
    if (dot(mirrored, n) > 1e-3)
    {
        HeightHit hit = height_march(set, origin, mirrored, reach, g[0].steps, start);
        float3 open_d;
        float3 light;
        change_along(g, hit, mirrored, turn, open_d, light);
        if (hit.blocked || hit.through < 1.0)
            mirror = saturate(luminance(light) / max(luminance(open_d), 1e-5));
    }
    float4 written = float4(clamp(share, float3(-MOST_SHARE), float3(MOST_SHARE)) + lamp_share, mirror);
    if (any(isnan(written)) || any(isinf(written)))
        written = float4(1.0);
    result[id.xy] = written;
}

// Directions a pane's march takes a frame: a pane is one point, with no neighbours to share with.
static const uint PANE_DIRECTIONS = 16u;

// One thread a pane of the glass (#465): the share of the open sky's irradiance the heights leave
// its outer face, gathered as `trace_main` gathers it for the wall round it, and averaged over
// the frames in the pane's own entry (a pane stands in the scene: nothing to reproject). The
// glass pass lit a pane's cloths with the open sky's whole amount, 1.15 to 1.6 times the light of
// the wall round them on a front that faces a green, and more in a narrow street.
[shader("compute")]
[numthreads(64, 1, 1)]
void panes_main(uint3 id : SV_DispatchThreadID)
{
    Gather* g = push.gather;
    uint i = id.x;
    if (i >= push.width)
        return;
    float4 r0 = g[0].pane_rows[3u * i];
    float4 r1 = g[0].pane_rows[3u * i + 1u];
    float4 r2 = g[0].pane_rows[3u * i + 2u];
    float3 outward = g[0].panes[2u * i + 1u].xyz;
    // A hidden pane, or none.
    if (!(any(r0 != 0.0) || any(r1 != 0.0) || any(r2 != 0.0)) || dot(outward, outward) < 1e-6)
        return;
    float4 middle = float4(g[0].panes[2u * i].xyz, 1.0);
    float3 p = float3(dot(r0, middle), dot(r1, middle), dot(r2, middle));
    float3 n = normalize(float3(dot(r0.xyz, outward), dot(r1.xyz, outward), dot(r2.xyz, outward)));
    HeightSet* set = g[0].heights;
    float3 origin = p - g[0].pane_origin.xyz;
    float top;
    float texel;
    // Past what the levels hold: the open sky's light, as before.
    if (!height_over(set, origin, 0u, top, texel))
    {
        g[0].pane_light[i] = float4(1.0);
        return;
    }
    // Clear of its house's column.
    origin += n * (1.5 * texel);
    float reach = g[0].sun_dir.w;
    float3 open = sh_irradiance(g[0].sky, n);
    float3 tangent = normalize(abs(n.y) < 0.99 ? cross(float3(0.0, 1.0, 0.0), n) : cross(float3(1.0, 0.0, 0.0), n));
    float3 bitangent = cross(n, tangent);
    uint2 seed = uint2(i & 1023u, i >> 10u);
    float turn = noise_at(seed, g[0].frame, float2(0.06711056, 0.00583715));
    float ring = noise_at(seed, g[0].frame, float2(0.00583715, 0.06711056));
    float start = noise_at(seed, g[0].frame, float2(0.0331, 0.0719));
    float3 change = float3(0.0);
    float3 lamps = float3(0.0);
    for (uint k = 0u; k < PANE_DIRECTIONS; k++)
    {
        // Cosine-weighted round the normal, as `trace_main`'s.
        float u = (float(k) + ring) / float(PANE_DIRECTIONS);
        float phi = 2.0 * PI * frac(turn + float(k) * 0.61803399);
        float r = sqrt(u);
        float3 d = normalize(tangent * (r * cos(phi)) + bitangent * (r * sin(phi)) + n * sqrt(max(1.0 - u, 0.0)));
        HeightHit hit = height_march(set, origin, d, reach, g[0].steps, frac(start + float(k) * 0.75487767));
        float3 open_d;
        float3 light;
        change += change_along(g, hit, d, turn, open_d, light);
        if (hit.blocked)
            lamps += hit_lamps(g, hit) * hit.through;
    }
    float3 share = clamp((open + change / float(PANE_DIRECTIONS)) / max(open, float3(1e-5)), float3(0.0), float3(MOST_SHARE));
    // The lamps' light off what the directions met, as the wall round the pane takes it (D-122).
    share += min(lamps / float(PANE_DIRECTIONS) / max(open, float3(1e-5)), float3(MOST_LAMP_SHARE));
    if (any(isnan(share)) || any(isinf(share)))
        share = float3(1.0);
    float4 kept = g[0].pane_light[i];
    float frames = any(isnan(kept)) || any(isinf(kept)) ? 0.0 : max(kept.a, 0.0);
    float held = min(frames + 1.0, HISTORY_FRAMES);
    g[0].pane_light[i] = float4(lerp(frames > 0.0 ? kept.rgb : share, share, 1.0 / held), held);
}

// One spatial pass of a fixed radius: the three by three marched pixels round each half-resolution
// pixel, by how near each is in depth and in the picture. Where none of them is of its surface,
// a negative alpha: the history alone then stands, or the open sky.
[shader("compute")]
[numthreads(8, 8, 1)]
void filter_main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= push.width || id.y >= push.height)
        return;
    Gather* g = push.gather;
    Texture2D<float4> input_image = g_sampled_images[NonUniformResourceIndex(push.input_image)];
    Texture2D<float> zs = g_sampled_images_r[NonUniformResourceIndex(push.z_image)];
    int spacing = int(g[0].spacing);
    int2 first = int2(g[0].first);
    int2 size = int2(push.width, push.height);
    float z = zs.Load(int3(id.xy, 0));
    // Where the pixel falls among the marched ones, and the marched pixel nearest to it.
    float2 among = float2(int2(id.xy) - first) / float(spacing);
    int2 nearest = int2(round(among));
    float4 sum = float4(0.0);
    float weight = 0.0;
    for (int y = -1; y <= 1; y++)
    {
        for (int x = -1; x <= 1; x++)
        {
            int2 marched = nearest + int2(x, y);
            int2 at = marched * spacing + first;
            if (any(marched < int2(0)) || any(at >= size))
                continue;
            if (abs(zs.Load(int3(at, 0)) - z) <= 0.02 * z)
            {
                float2 apart = float2(marched) - among;
                float w = exp(-0.5 * dot(apart, apart));
                sum += w * input_image.Load(int3(marched, 0));
                weight += w;
            }
        }
    }
    g_storage_images_rgba16f[NonUniformResourceIndex(push.output_image)][id.xy] = weight > 0.0 ? sum / weight : float4(1.0, 1.0, 1.0, -1.0);
}

// The one temporal pass: each pixel's share averaged with what its place held over the frames
// before, where its depth says it is the same surface; beside it, how many frames that is.
[shader("compute")]
[numthreads(8, 8, 1)]
void temporal_main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= push.width || id.y >= push.height)
        return;
    Gather* g = push.gather;
    float4 now = g_sampled_images[NonUniformResourceIndex(push.input_image)].Load(int3(id.xy, 0));
    float z = g_sampled_images_r[NonUniformResourceIndex(push.z_image)].Load(int3(id.xy, 0));
    RWTexture2D<float4> result = g_storage_images_rgba16f[NonUniformResourceIndex(push.output_image)];
    RWTexture2D<float2> counts = g_storage_images_rg16f[NonUniformResourceIndex(push.count_image)];
    // No marched pixel of its surface round it this frame: what its place held, or the open sky.
    bool none = now.a < 0.0;
    if (none)
        now = float4(1.0);
    result[id.xy] = now;
    counts[id.xy] = float2(none ? 0.0 : 1.0, 0.0);
    if (g[0].reset != 0u || z >= SKY_Z)
        return;
    float2 uv = (float2(id.xy) + float2(0.5)) / float2(push.width, push.height);
    // Where the same point stood in the last frame's picture: through this frame's clip space,
    // whose depth is the near plane's view depth over the point's.
    float4 q = mul(g[0].world_from_clip, float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0));
    float at_near = dot(g[0].clip_w.xyz, q.xyz / q.w) + g[0].clip_w.w;
    float4 before = mul(g[0].previous_from_current, float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, at_near / z, 1.0));
    float2 last_uv = before.w > 0.0 ? float2(0.5, -0.5) * before.xy / before.w + float2(0.5) : float2(-1.0);
    if (any(last_uv < float2(0.0)) || any(last_uv >= float2(1.0)))
        return;
    float kept_z = g_sampled_images_r[NonUniformResourceIndex(push.last_z_image)].SampleLevel(g_samplers[SAMPLER_NEAREST_CLAMP], last_uv, 0.0);
    float4 kept = g_sampled_images[NonUniformResourceIndex(push.last_image)].SampleLevel(g_samplers[SAMPLER_LINEAR_CLAMP], last_uv, 0.0);
    float frames = g_sampled_images[NonUniformResourceIndex(push.last_count_image)].SampleLevel(g_samplers[SAMPLER_NEAREST_CLAMP], last_uv, 0.0).r;
    // Another surface, nothing kept, or a value that is no number (kept, it would stay for good).
    // The same surface stood at another depth in the last frame's view where the camera has moved
    // along it: `before` comes from this frame's clip space over its w, so its w is the last
    // frame's depth over this one's. Against this frame's depth, a camera gliding forward at 20 m/s
    // (a third of a metre a frame) lost the history of everything nearer than 7 m, and the shade
    // there showed each frame's few directions as dots (#475).
    float last_z = z * before.w;
    if (!(abs(kept_z - last_z) <= 0.05 * last_z) || !(frames >= 1.0) || any(isnan(kept)) || any(isinf(kept)))
        return;
    // What was gathered while the surface stood further off was gathered coarser: a marched pixel
    // covered more of it, by the square of how much further. As the camera comes nearer, the
    // frames kept count for that much less, so the history shortens with the approach: kept whole
    // at 20 m/s, the shade near the camera was 13 % too light, of light gathered 10 to 20 m back.
    float nearer = z / last_z;
    if (nearer < 0.999)
        frames = max(frames * nearer * nearer, 1.0);
    if (none)
    {
        result[id.xy] = kept;
        counts[id.xy] = float2(frames, 0.0);
        return;
    }
    float held = min(frames + 1.0, HISTORY_FRAMES);
    result[id.xy] = lerp(kept, now, 1.0 / held);
    counts[id.xy] = float2(held, 0.0);
}
