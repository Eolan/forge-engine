// The reflection cubes as their readers see them (D-108, steps 3 and 4): the records (`GpuCube`,
// `GpuCubeSet` in crates/forge-render/src/reflection_cubes.rs), where a direction falls in a tile,
// which cubes a point is in, and a surface's light from them, for the resolve (meshlet.slang), the
// fog's froxels and the particles.
module reflection_cubes;

import bindless;
import probes;

// Mirrors `GpuCube`, `GpuCubeSet`.
public struct Cube
{
    public float4 center; // the point its faces were drawn from, in the scene frame; w: how far it has faded in
    public float4 lo;     // its lowest corner, in its own frame (`cube_turned`); w: its axis's x
    public float4 hi;     // its highest corner, in its own frame; w: its axis's z
    public uint4 tile;    // its tile, in tiles
    // Its openings (`CubePortal`, #417), two records each: the middle (scene frame) and the half
    // width; the way in (x, z), the half height, how far it stands back in its wall. A half width
    // of 0: none, and none after it.
    public float4 portals[8];
};

public struct CubeSet
{
    public uint image;
    public uint count;     // those the shading looks through: the nearest, up to `CUBE_LIST`
    public uint total;     // all that hold a tile: past `count`, for the pass that settles a cube
    public uint pad;
    public Cube cubes[64]; // `CUBE_CAPACITY`, the nearest first
};

public static const uint CUBE_TILES = 8u;        // `reflection_cubes::CUBE_TILES`
public static const uint CUBE_TILE_TEXELS = 256u;
public static const float CUBE_LAST_LEVEL = 4.0; // the roughest that reads a reflection
public static const uint CUBE_DIFFUSE_LEVEL = 5u; // `CUBE_LEVELS` - 1: the diffuse light, by the normal
public static const float CUBE_ROUGHEST = 0.42;  // where a row stops asking for this reflection
public static const float CUBE_PAST_ITS_WALLS = 1.0; // metres a cube is read beyond its volume
public static const uint CUBE_PICKED = 3u;        // cubes blended at a point
public static const float CUBE_STREET_BLEND = 8.0; // metres over which a street cube's weight rises from its walls
public static const uint CUBE_PORTALS = 4u;       // `reflection_cubes::CUBE_PORTALS`: a cube's openings
// Where a tile's diffuse level keeps what is not its light, in its texels' alpha (the shading reads
// the colour alone): texel CUBE_KEPT_GAIN and the two after, the room's gain per channel; CUBE_KEPT_BOUNCE
// and the two after, its first bounce's mean; CUBE_KEPT_PORTAL + 3 k and the two after, the light
// that comes in through opening k (`cube_diffuse_main` writes them, `cube_portal_light` reads the last).
public static const uint CUBE_KEPT_GAIN = 0u;
public static const uint CUBE_KEPT_BOUNCE = 3u;
public static const uint CUBE_KEPT_PORTAL = 6u;
public static const uint CUBE_DIFFUSE_SIDE = 8u;   // texels along a side of a tile's diffuse level
// The least of the half-space over a surface an opening fills for its light to be read: under it
// the light is nothing.
static const float CUBE_PORTAL_LEAST = 2e-3;
// How far an opening is for its size, the distance squared over its half diagonal's, for its light
// to be taken from its middle alone (`cube_portal_light`): three half diagonals away.
static const float CUBE_PORTAL_FAR = 9.0;

// A point or a direction of the scene frame in cube `c`'s own: the scene's turned about the
// vertical so that x runs along the cube's axis (`CubeVolume::turned`). A room's box stands turned
// with its room (#415); a record with no axis is along the scene's.
public float3 cube_turned(Cube c, float3 p)
{
    float2 axis = (c.lo.w == 0.0 && c.hi.w == 0.0) ? float2(1.0, 0.0) : float2(c.lo.w, c.hi.w);
    return float3(p.x * axis.x + p.z * axis.y, p.y, p.z * axis.x - p.x * axis.y);
}

// `cube_turned` undone: a direction of the cube's frame in the scene's.
public float3 cube_unturned(Cube c, float3 p)
{
    float2 axis = (c.lo.w == 0.0 && c.hi.w == 0.0) ? float2(1.0, 0.0) : float2(c.lo.w, c.hi.w);
    return float3(p.x * axis.x - p.z * axis.y, p.y, p.z * axis.x + p.x * axis.y);
}

// Beyond a room's box (`cube_pick_among`): how far its cube reaches a surface that looks sideways
// to the room (a jamb, a reveal: a wall's thickness), metres, and the cosine past which a surface
// looks away from the room and takes none of it.
static const float CUBE_SIDEWAYS_REACH = 0.5;
static const float CUBE_LOOKS_AWAY = 0.4;

// Where direction `d` falls in a tile, as fractions of the tile, the level's texel and a half kept
// clear of its edge. `cube_prefilter_main` has the same.
public float2 cube_in_tile(float3 d, uint level)
{
    float2 p = oct_encode(d) * 0.5 + float2(0.5);
    float inset = 1.0 / float(CUBE_TILE_TEXELS >> level);
    return float2(inset) + p * (1.0 - 2.0 * inset);
}

// The cubes point `p` is deepest in, up to CUBE_PICKED, and their weights: a room's before a
// street's whatever their order, so that the room it is in counts most across a wall shared by two.
// It reaches past its walls a little, for what hangs on them or stands in a doorway. A cube's
// weight rises over its first half metre inside; a street cube's over CUBE_STREET_BLEND, so that
// the lightest dropped for a fourth is light and the open sky takes over smoothly where the street
// cubes end; each by how far it has faded in (`Cube::center.w`); and a street cube's by what the
// rooms there leave it.
// `face`: a face being drawn, which counts cubes not yet whole too (they are dark), all at once.
// `cover`: how much of the point the cubes cover, from their walls and fades, not the street
// cubes' wider blend: near a street cube's walls the cube still stands for the place, not the sky.
public void cube_pick(CubeSet* set, float3 p, float3 facing, bool face, out uint found[CUBE_PICKED], out float weight[CUBE_PICKED], out float cover)
{
    cube_pick_among(set, p, facing, face, false, found, weight, cover);
}

// `cube_pick`, with `rooms_only` among the rooms' cubes alone: the street cubes left out, where
// the open sky's light comes as the heights seen from above leave it (D-108 step 6).
// `facing`: the way the surface at `p` looks (its normal, or a ray leaving it); zero for a point
// in the air. Beyond a room's box its cube lights what looks into the room over its whole reach,
// what looks sideways over a wall's thickness, and nothing that looks away (#415): a wall is
// thinner than CUBE_PAST_ITS_WALLS, so a house's outer face lay in its rooms' reach and took their
// light looking outwards, and the village's fronts were black without rays.
public void cube_pick_among(CubeSet* set, float3 p, float3 facing, bool face, bool rooms_only, out uint found[CUBE_PICKED], out float weight[CUBE_PICKED], out float cover)
{
    cover = 0.0;
    float rank[CUBE_PICKED];
    for (uint k = 0u; k < CUBE_PICKED; k++)
    {
        found[k] = set[0].count;
        weight[k] = 0.0;
        rank[k] = 0.0;
    }
    for (uint i = 0u; i < set[0].count; i++)
    {
        Cube c = set[0].cubes[i];
        if (c.tile.z == 0u && !face)
            continue;
        if (rooms_only && c.tile.w == 0u)
            continue;
        float3 q = cube_turned(c, p);
        float3 within = min(q - c.lo.xyz, c.hi.xyz - q);
        float3 inside = within + float3(CUBE_PAST_ITS_WALLS);
        float edge = min(inside.x, min(inside.y, inside.z));
        bool room = c.tile.w != 0u;
        float keep = 1.0;
        if (room && any(within < 0.0) && any(facing != 0.0))
        {
            // Outside the room: the way from the box's nearest point to `p`, and how much the
            // surface looks along it.
            float3 off = q - clamp(q, c.lo.xyz, c.hi.xyz);
            float dist = length(off);
            float away = dot(normalize(cube_turned(c, facing)), off) / max(dist, 1e-4);
            float reach = lerp(CUBE_PAST_ITS_WALLS, CUBE_SIDEWAYS_REACH, saturate(away / 0.3 + 1.0));
            keep = saturate((CUBE_LOOKS_AWAY - away) / 0.3) * saturate((reach - dist) / 0.15);
            if (keep <= 0.0)
                continue;
        }
        // A street cube fades to the open sky over its outer metres: no line where it ends.
        float covers = keep * saturate(edge / 0.5) * (room ? 1.0 : saturate(edge / CUBE_STREET_BLEND)) * (face ? 1.0 : c.center.w);
        cover = max(cover, covers);
        float w = covers;
        if (w <= 0.0)
            continue;
        float here = w + (room ? 1e4 : 0.0);
        // In among those kept, the heaviest first.
        uint at = CUBE_PICKED;
        for (uint k = 0u; k < CUBE_PICKED; k++)
        {
            if (at == CUBE_PICKED && here > rank[k])
                at = k;
        }
        if (at == CUBE_PICKED)
            continue;
        for (uint k = CUBE_PICKED - 1u; k > at; k--)
        {
            found[k] = found[k - 1u];
            weight[k] = weight[k - 1u];
            rank[k] = rank[k - 1u];
        }
        found[at] = i;
        weight[at] = w;
        rank[at] = here;
    }
    // Inside a room its cube is the light: the street cubes' views from outside count only as far
    // as the rooms leave room for them (they rank after the rooms, so the rooms are all in front).
    float room_cover = 0.0;
    for (uint k = 0u; k < CUBE_PICKED; k++)
    {
        if (found[k] < set[0].count && set[0].cubes[found[k]].tile.w != 0u)
            room_cover = max(room_cover, weight[k]);
    }
    for (uint k = 0u; k < CUBE_PICKED; k++)
    {
        if (found[k] < set[0].count && set[0].cubes[found[k]].tile.w == 0u)
            weight[k] *= 1.0 - room_cover;
    }
}

// A room's light from its cube (D-108, step 4): what the cubes of `set` hold for a surface at `p`
// (the scene frame) with normal `n`, rgb in the units of the sky's irradiance; a: how much of the point they cover. A
// cube's own faces, drawn before it has any light, count a cube not yet whole as dark: its first
// round is the direct light alone, and the others build on it.
// For a point in the air (a particle, a froxel): `n` is the way the light is asked for, not a
// surface's, so no cube is left for it.
public float4 cube_ambient_in(CubeSet* set, float3 p, float3 n, bool face)
{
    return cube_ambient_facing(set, p, n, float3(0.0), face, false);
}

// `cube_ambient_in` for a surface, with `rooms_only` from the rooms' cubes alone
// (`cube_pick_among`): its normal is the way it looks.
public float4 cube_ambient_among(CubeSet* set, float3 p, float3 n, bool face, bool rooms_only)
{
    return cube_ambient_facing(set, p, n, n, face, rooms_only);
}

// Opening `k` of cube `c`: its middle, the way in, its side along the wall, its half sizes and how
// far it stands back in its wall. False where the cube has no such opening (and none after it).
public bool cube_portal(Cube c, uint k, out float3 middle, out float3 inward, out float3 along, out float2 half, out float depth)
{
    float4 a = c.portals[2u * k];
    float4 b = c.portals[2u * k + 1u];
    middle = a.xyz;
    inward = float3(b.x, 0.0, b.y);
    along = float3(-b.y, 0.0, b.x);
    half = float2(a.w, b.z);
    depth = b.w;
    return a.w > 0.0;
}

// Whether direction `d` from cube `c`'s point leaves its room through one of its openings: what
// it meets is the light that comes in, which `cube_portal_light` gives each surface, and the
// cube's own diffuse light leaves out (`cube_diffuse_main`).
public bool cube_through_portal(Cube c, float3 d)
{
    for (uint k = 0u; k < CUBE_PORTALS; k++)
    {
        float3 middle;
        float3 inward;
        float3 along;
        float2 half;
        float depth;
        if (!cube_portal(c, k, middle, inward, along, half, depth))
            break;
        float out_of = -dot(d, inward);
        float to = dot(c.center.xyz - middle, inward);
        if (out_of <= 1e-4 || to <= 0.0)
            continue;
        float3 at = c.center.xyz + d * (to / out_of) - middle;
        if (abs(dot(at, along)) <= half.x && abs(at.y) <= half.y)
            return true;
    }
    return false;
}

// An edge's term of Lambert's formula for a polygon's light (`lamp_edge_term` in meshlet.slang):
// the angle the edge from `a` to `b` (directions from the surface) spans, times the cosine between
// `n` and its plane's normal.
float cube_edge_term(float3 a, float3 b, float3 n)
{
    float3 c = cross(normalize(a), normalize(b));
    float s = length(c);
    return s > 1e-9 ? atan2(s, dot(normalize(a), normalize(b))) * dot(c, n) / s : 0.0;
}

// How much of the half-space over a surface facing `n` the rectangle of middle `c` (from the
// surface) and half sides `u` and `v` fills, by the cosine: its projected solid angle, by Lambert's
// formula for a polygon, clipped at the surface's horizon (`lamp_rect_share`, #369). At most pi.
float cube_rect_seen(float3 c, float3 u, float3 v, float3 n)
{
    float sum = 0.0;
    float3 first = float3(0.0);
    float3 last = float3(0.0);
    bool started = false;
    [unroll]
    for (uint k = 0u; k < 4u; k++)
    {
        uint k1 = (k + 1u) & 3u;
        float3 a = c + u * ((k == 1u || k == 2u) ? 1.0 : -1.0) + v * (k >= 2u ? 1.0 : -1.0);
        float3 b = c + u * ((k1 == 1u || k1 == 2u) ? 1.0 : -1.0) + v * (k1 >= 2u ? 1.0 : -1.0);
        float da = dot(n, a);
        float db = dot(n, b);
        if (da >= 0.0)
        {
            if (started)
                sum += cube_edge_term(last, a, n);
            else
                first = a;
            started = true;
            last = a;
        }
        if ((da >= 0.0) != (db >= 0.0))
        {
            float3 x = a + (b - a) * (da / (da - db));
            if (started)
                sum += cube_edge_term(last, x, n);
            else
                first = x;
            started = true;
            last = x;
        }
    }
    if (started)
        sum += cube_edge_term(last, first, n);
    return 0.5 * abs(sum);
}

// The light a surface at `p` facing `n` takes through cube `c`'s openings (#417), in its diffuse
// level's units: for each, the mean of what the cube sees through it from its own point (kept with
// its diffuse level, CUBE_KEPT_PORTAL: the frame and the bars of a window in it, which let nothing
// in), times how much of the surface's half-space the rectangle fills. Nothing shades it but the
// horizon: a room's furniture casts no shadow in it.
// A cube sees its room from its middle and gave every wall the daylight's share it saw there;
// the daylight lands on what stands by the opening, the reveal, the floor under a window, the
// walls beside a door.
public float3 cube_portal_light(CubeSet* set, Cube c, float3 p, float3 n)
{
    // Until its faces are all drawn, what it sees through an opening is not there.
    if (c.tile.z == 0u)
        return float3(0.0);
    Texture2D<float4> atlas = g_sampled_images[NonUniformResourceIndex(set[0].image)];
    float3 light = float3(0.0);
    for (uint k = 0u; k < CUBE_PORTALS; k++)
    {
        float3 middle;
        float3 inward;
        float3 along;
        float2 half;
        float depth;
        if (!cube_portal(c, k, middle, inward, along, half, depth))
            break;
        float3 to = middle - p;
        // From the room's side alone.
        if (dot(to, inward) >= 0.0)
            continue;
        // An opening stands back in its wall: from in front of the wall, what shows of it is what
        // the hole in the wall's inner face leaves, the same rectangle `depth` nearer. From the
        // side the wall's own thickness hides the rest (the floor under a window took a fifth too
        // much). A surface in the recess itself sees it whole.
        float2 lo = -half;
        float2 hi = half;
        float before = -dot(to, inward) - depth;
        if (depth > 0.0 && before > 1e-3)
        {
            float2 at = float2(-dot(to, along), -to.y);
            float grow = (before + depth) / before;
            lo = max(lo, at + (-half - at) * grow);
            hi = min(hi, at + (half - at) * grow);
            if (any(hi <= lo))
                continue;
        }
        float2 shown = 0.5 * (lo + hi);
        float2 sides = 0.5 * (hi - lo);
        float3 from_here = to + along * shown.x + float3(0.0, shown.y, 0.0);
        float away2 = dot(from_here, from_here);
        float seen;
        if (away2 > CUBE_PORTAL_FAR * dot(sides, sides))
        {
            // Far for its size: its area by the two cosines over the distance squared, within a
            // few hundredths of the polygon's light and a tenth of its cost.
            float3 d = from_here * rsqrt(away2);
            seen = 4.0 * sides.x * sides.y * max(dot(n, d), 0.0) * max(-dot(inward, d), 0.0) / away2;
        }
        else
            seen = cube_rect_seen(from_here, along * sides.x, float3(0.0, sides.y, 0.0), n);
        if (seen <= CUBE_PORTAL_LEAST)
            continue;
        float3 comes_in;
        for (uint channel = 0u; channel < 3u; channel++)
        {
            uint kept = CUBE_KEPT_PORTAL + 3u * k + channel;
            uint2 texel = c.tile.xy * CUBE_DIFFUSE_SIDE + uint2(kept % CUBE_DIFFUSE_SIDE, kept / CUBE_DIFFUSE_SIDE);
            comes_in[channel] = atlas.Load(int3(texel, CUBE_DIFFUSE_LEVEL)).a;
        }
        light += max(comes_in, float3(0.0)) * (seen / 3.14159265);
    }
    return light;
}

float4 cube_ambient_facing(CubeSet* set, float3 p, float3 n, float3 facing, bool face, bool rooms_only)
{
    if (set == nullptr)
        return float4(0.0);
    uint found[CUBE_PICKED];
    float weight[CUBE_PICKED];
    float cover;
    cube_pick_among(set, p, facing, face, rooms_only, found, weight, cover);
    float3 sum = float3(0.0);
    float total = 0.0;
    for (uint k = 0u; k < CUBE_PICKED; k++)
    {
        if (found[k] >= set[0].count)
            continue;
        float w = weight[k];
        Cube c = set[0].cubes[found[k]];
        if (c.tile.z != 0u)
        {
            float2 uv = (float2(c.tile.xy) + cube_in_tile(n, CUBE_DIFFUSE_LEVEL)) / float(CUBE_TILES);
            float3 light = g_sampled_images[NonUniformResourceIndex(set[0].image)].SampleLevel(g_samplers[SAMPLER_LINEAR_CLAMP], uv, float(CUBE_DIFFUSE_LEVEL)).rgb;
            // A surface's, through the room's openings; a point in the air takes the room's own.
            if (any(facing != 0.0))
                light += cube_portal_light(set, c, p, n);
            sum += w * light;
        }
        total += w;
    }
    return float4(total > 0.0 ? sum / total : float3(0.0), total > 0.0 ? cover : 0.0);
}
