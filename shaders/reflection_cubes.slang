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
    public uint4 tile;    // its tile, in tiles; z: CUBE_WHOLE, and its room's outer walls from CUBE_OUTER_SHIFT; w: 0 a street's, else its room's region and 1
};

public struct CubeSet
{
    public uint image;
    public uint count;     // those the shading looks through: the nearest, up to `CUBE_LIST`
    public uint total;     // all that hold a tile: past `count`, for the pass that settles a cube
    public uint pad;
    public Cube cubes[64]; // `CUBE_CAPACITY`, the nearest first
    // The flat patches each cube lights its room from (#417), CUBE_PATCHES a cube in the cubes'
    // order, four records each: the middle (scene frame) and what it is (0 none, and none after
    // it; CUBE_PATCH_OPENING an opening of the room's, `CubePortal`, CUBE_PATCH_OUTDOORS one
    // that leads outdoors, CUBE_PATCH_SHUT one a curtain is drawn across; CUBE_PATCH_SUN + k the sun's
    // patch on the floor inside opening k); the way its first side runs and that side's half
    // length; its second side's; the way it lights and, an opening's, how far it stands back in
    // its wall. Beside the cubes, not in them: a cube's record is copied by every pixel that
    // looks through the list.
    public float4 patches[4096]; // 64 cubes, CUBE_PATCHES each, four records
    // The grid over the listed cubes (`GpuCubeSet::cells`): its first cell's corner (x, z), 1 / a
    // cell's side, 1 where it is laid; per cell two words, the cubes whose reach meets it, a byte
    // each in the list's order, 0xFF after the last, a first byte of 0xFE for the whole list.
    public float4 grid;
    // xyz: where the camera stood; w: how near it every room's cube is listed (#427).
    public float4 reach;
    public uint4 cells[2048]; // CUBE_GRID x CUBE_GRID cells, two words each, two cells a record
    // Every opening of each listed cube's room (`GpuCubeSet::outlines`), CUBE_OUTLINES a cube in
    // the list's order, two records each: its middle (scene frame) and what it is (0 none, and
    // none after it; 1 an opening, CUBE_OUTLINE_SHUT one a curtain is drawn across; a room's
    // first with CUBE_OUTLINE_MORE added where the room has more); the way in (x, z), its half
    // width and its half height. Where a room's cube lights past its box (`cube_reaches_out`).
    public float4 outlines[1024]; // 32 listed cubes, CUBE_OUTLINES each, two records
};

public static const uint CUBE_GRID = 64u;      // `reflection_cubes::CUBE_GRID`
public static const uint CUBE_CELL_MOST = 8u;  // the most cubes a cell names

public static const uint CUBE_TILES = 8u;        // `reflection_cubes::CUBE_TILES`
public static const uint CUBE_TILE_TEXELS = 256u;
public static const float CUBE_LAST_LEVEL = 4.0; // the roughest that reads a reflection
public static const uint CUBE_DIFFUSE_LEVEL = 5u; // `CUBE_LEVELS` - 1: the diffuse light, by the normal
public static const float CUBE_ROUGHEST = 0.42;  // where a row stops asking for this reflection
public static const float CUBE_PAST_ITS_WALLS = 1.0; // metres a cube is read beyond its volume
public static const uint CUBE_PICKED = 3u;        // cubes blended at a point
public static const float CUBE_STREET_BLEND = 8.0; // metres over which a street cube's weight rises from its walls
public static const uint CUBE_PATCHES = 16u;      // `reflection_cubes::CUBE_PATCHES`: a cube's openings (eight at most) and the sun's patches inside them
public static const float CUBE_PATCH_OPENING = 1.0;
public static const float CUBE_PATCH_OUTDOORS = 1.5; // an opening that leads outdoors (#460): its sky is held to its half-space's mean
public static const float CUBE_PATCH_SHUT = 1.25; // an opening a curtain is drawn across (#469): no sky held through it
public static const uint CUBE_LISTED = 32u;       // `reflection_cubes::CUBE_LIST`: the cubes the shading looks through, at most
public static const uint CUBE_WHOLE = 1u;         // `Cube::tile.z`: the cube has been drawn whole
public static const uint CUBE_OUTER_SHIFT = 4u;   // `Cube::tile.z` from this bit on: its room's outer walls, its box's -x, +x, -z and +z sides (`CubeVolume::outer`)
public static const uint CUBE_OUTLINES = 16u;     // `reflection_cubes::CUBE_OUTLINES`: the openings of a room the table says the outlines of
public static const float CUBE_OUTLINE_SHUT = 2.0; // an outline's kind: 1 an opening, 2 one a curtain is drawn across
public static const float CUBE_OUTLINE_MORE = 4.0; // added to a room's first: the room has more openings than the table says
public static const float CUBE_PATCH_SUN = 2.0;   // and the opening it lies inside, added
// Where a tile's diffuse level keeps what is not its light, in its texels' alpha (the shading reads
// the colour alone): texel CUBE_KEPT_GAIN and the two after, the room's gain per channel; CUBE_KEPT_BOUNCE
// and the two after, its first bounce's mean; CUBE_KEPT_PORTAL + 3 k and the two after, the light
// that comes in through opening k (`cube_diffuse_main` writes them, `cube_portal_light` reads the last).
public static const uint CUBE_KEPT_GAIN = 0u;
public static const uint CUBE_KEPT_BOUNCE = 3u;
public static const uint CUBE_KEPT_PORTAL = 6u;
// After the patches' light, which of them stand, a bit each, eight to a texel (a half float holds
// no sixteen): the openings that bring the most light (#466), the sun's patch where the cube sees
// the floor there lit by the sun (`cube_diffuse_main`).
public static const uint CUBE_KEPT_STANDS = CUBE_KEPT_PORTAL + 3u * CUBE_PATCHES;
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
// How far outside a room's box a point still stands in the room (`cube_pick_among`), metres: the
// boxes are the rooms' prisms, fitted to the walls' faces.
static const float CUBE_IN_BOX = 0.05;

// Where direction `d` falls in a tile, as fractions of the tile, the level's texel and a half kept
// clear of its edge. `cube_prefilter_main` has the same.
public float2 cube_in_tile(float3 d, uint level)
{
    float2 p = oct_encode(d) * 0.5 + float2(0.5);
    float inset = 1.0 / float(CUBE_TILE_TEXELS >> level);
    return float2(inset) + p * (1.0 - 2.0 * inset);
}

// The cubes the grid cell of `p` names, a byte each in the list's order (0xFF after the last), or
// `whole`: the whole list (no grid, or more than CUBE_CELL_MOST there). None outside the grid,
// where no cube reaches.
uint2 cube_cell(CubeSet* set, float3 p, out bool whole)
{
    uint2 named = uint2(0xFFFFFFFFu);
    whole = set[0].grid.w == 0.0;
    if (!whole)
    {
        float2 at = (p.xz - set[0].grid.xy) * set[0].grid.z;
        if (all(at >= 0.0) && all(at < float(CUBE_GRID)))
        {
            uint k = uint(at.y) * CUBE_GRID + uint(at.x);
            uint4 pair = set[0].cells[k >> 1u];
            named = (k & 1u) != 0u ? pair.zw : pair.xy;
            whole = (named.x & 0xFFu) == 0xFEu;
        }
    }
    return named;
}

// Whether a point `off` past cube `c`'s box (its own frame, from the box's nearest point) stands
// past one of its room's outer walls: the side of the box it is past the most, not over or under
// it.
bool cube_past_outer_wall(Cube c, float3 off)
{
    float3 a = abs(off);
    if (a.y > max(a.x, a.z))
        return false;
    uint side = a.x >= a.z ? (off.x < 0.0 ? 0u : 1u) : (off.z < 0.0 ? 2u : 3u);
    return ((c.tile.z >> (CUBE_OUTER_SHIFT + side)) & 1u) != 0u;
}

// Whether `p` stands in a listed room's box, or within `margin` of it (#427), where the list can
// tell: `known` false past the reach within which every room's cube is listed. `region`: that
// room's (`Cube::tile.w` less one, `CubeVolume::region`), 0xFFFFFFFF where its cube names none.
// `facing`: the way the surface at `p` looks, as `cube_pick_among`'s; zero for a point in the air.
public bool cube_in_room(CubeSet* set, float3 p, float3 facing, float margin, out bool known, out uint region)
{
    region = 0xFFFFFFFFu;
    known = set != nullptr && length(p - set[0].reach.xyz) < set[0].reach.w;
    if (!known)
        return false;
    bool whole;
    uint2 named = cube_cell(set, p, whole);
    uint looked = whole ? set[0].count : CUBE_CELL_MOST;
    for (uint j = 0u; j < looked; j++)
    {
        uint i = whole ? j : ((j < 4u ? named.x : named.y) >> (8u * (j & 3u))) & 0xFFu;
        if (i == 0xFFu)
            break;
        Cube c = set[0].cubes[i];
        if (c.tile.w == 0u)
            continue;
        float3 q = cube_turned(c, p);
        if (all(q >= c.lo.xyz - margin) && all(q <= c.hi.xyz + margin))
        {
            // The outer face of an outer wall is the outside's (#472): past the box, looking
            // away from it, past a side the house's body ends behind. A wall thinner than the
            // margin had its outer face in its room: it took the room's lamps for the street's,
            // and stood unlit under a street lamp by night (a house's side wall 0.021 cd/m2
            // where a path tracer has 0.063). Not every face that looks away: the walls of a
            // place no room's box holds (a landing) stand in the margin of the room behind them,
            // inside the house, and took every lamp in reach as the outside's (0.53 -> 0.99
            // cd/m2 by night where a path tracer has 0.055).
            float3 off = q - clamp(q, c.lo.xyz, c.hi.xyz);
            float dist = length(off);
            if (dist > CUBE_IN_BOX && any(facing != 0.0)
                && dot(normalize(cube_turned(c, facing)), off) > CUBE_LOOKS_AWAY * dist
                && cube_past_outer_wall(c, off))
                continue;
            region = c.tile.w >= 2u ? c.tile.w - 1u : 0xFFFFFFFFu;
            return true;
        }
    }
    return false;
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

// How far past the sides of a room's opening a point still stands in it, metres: its reveal's
// faces are at its sides.
static const float CUBE_OPENING_EDGE = 0.1;
// How far in from an opening's far side its wall's inner face is at most, metres: a point further
// in stands in the room's box, or past the room.
static const float CUBE_OPENING_DEEP = 0.7;
// How far past an opening its pane stands, metres (a window's glass: its inner face 5 mm past the
// room's side of its recess, its outer 25 mm, `city-plan`'s regions), and how much a surface
// there looks back in through the opening, the cosine, to keep the room's light: the curtain's
// inner face does, a frame's bar looking across the opening does not.
static const float CUBE_PANE_SKIN = 0.03;
static const float CUBE_LOOKS_IN = 0.2;

// Whether the room of listed cube `cube` lights `p`, a point outside its box, by more than the
// box's skin where `past_skin`; `facing` as `cube_pick_among`'s, the scene frame.
// Past its box a room's cube lights what stands in one of the room's openings (the outline of
// each, carried along the way in: a doorway, a window's recess and its reveal) and nothing else
// (#471). All round the box it lit whatever looked back into the room within a metre, through a
// roof or a wall: the wall above a lean-to's roof looked down into the lean-to's lit room and
// read 0.120 cd/m2 by night where a path tracer has 0.018, and a door's frame took the light of
// the room beside it. A room whose openings are not said (a cube given by hand), or that has
// more than the table holds, keeps that reach.
// And nothing past an opening a curtain is drawn across, on the street's side of it, but the
// curtain's own inner face: the window's frame bars and their sides, its outer reveal and its
// sill, the bush before it. The room's light does not pass the curtain: they stood lit round it
// by night, a bar of the frame 4.3 cd/m2 where a path tracer has 0.006 (#469). Past a window with
// no curtain drawn they keep the room's light: there the path tracer's reveal is lit by the room
// too (0.52 cd/m2, 0.30 here).
bool cube_reaches_out(CubeSet* set, uint cube, float3 p, float3 facing, bool past_skin)
{
    if (cube >= CUBE_LISTED)
        return true;
    uint first = cube * CUBE_OUTLINES * 2u;
    float what = set[0].outlines[first].w;
    bool at_one = !past_skin || what <= 0.0 || what >= CUBE_OUTLINE_MORE;
    for (uint k = 0u; k < CUBE_OUTLINES; k++)
    {
        float4 a = set[0].outlines[first + 2u * k];
        if (a.w <= 0.0)
            break;
        float4 b = set[0].outlines[first + 2u * k + 1u];
        float3 off = p - a.xyz;
        if (abs(b.x * off.z - b.y * off.x) >= b.z + CUBE_OPENING_EDGE || abs(off.y) >= b.w + CUBE_OPENING_EDGE)
            continue;
        // How far in from the opening's far side, towards the room.
        float into = b.x * off.x + b.y * off.z;
        if (into > CUBE_OPENING_DEEP)
            continue;
        float kind = a.w >= CUBE_OUTLINE_MORE ? a.w - CUBE_OUTLINE_MORE : a.w;
        if (kind == CUBE_OUTLINE_SHUT && into < 0.0
            && (into < -CUBE_PANE_SKIN || dot(facing, float3(b.x, 0.0, b.y)) < CUBE_LOOKS_IN))
            return false;
        at_one = true;
    }
    return at_one;
}

// `cube_pick`, with `rooms_only` among the rooms' cubes alone: the street cubes left out, where
// the open sky's light comes as the heights seen from above leave it (D-108 step 6).
// `facing`: the way the surface at `p` looks (its normal, or a ray leaving it); zero for a point
// in the air. Beyond a room's box its cube lights what looks into the room over its whole reach,
// what looks sideways over a wall's thickness, and nothing that looks away (#415): a wall is
// thinner than CUBE_PAST_ITS_WALLS, so a house's outer face lay in its rooms' reach and took their
// light looking outwards, and the village's fronts were black without rays. That reach is for a
// point in no room's box (a jamb, a reveal, a doorway, the house's outside): one in a room takes
// the rooms whose box holds it.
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
    // The cubes the point's grid cell names, in the list's order, or the whole list: those whose
    // reach the cell does not meet cover nothing there.
    bool whole;
    uint2 named = cube_cell(set, p, whole);
    uint looked = whole ? set[0].count : CUBE_CELL_MOST;
    // Inside a room's box, the rooms whose box holds it are the point's light, and no other room's
    // reach past its walls: the hall's floor and ceiling beside a room's wall look sideways to that
    // room, within the half metre its jambs take, and took its light, a bright strip along the
    // wall's foot and head where the room's lamp hung (#429).
    bool in_a_room = false;
    for (uint j = 0u; j < looked && !in_a_room; j++)
    {
        uint i = whole ? j : ((j < 4u ? named.x : named.y) >> (8u * (j & 3u))) & 0xFFu;
        if (i == 0xFFu)
            break;
        Cube c = set[0].cubes[i];
        if (c.tile.w == 0u)
            continue;
        float3 q = cube_turned(c, p);
        in_a_room = all(q >= c.lo.xyz - CUBE_IN_BOX) && all(q <= c.hi.xyz + CUBE_IN_BOX);
    }
    for (uint j = 0u; j < looked; j++)
    {
        uint i = whole ? j : ((j < 4u ? named.x : named.y) >> (8u * (j & 3u))) & 0xFFu;
        if (i == 0xFFu)
            break;
        Cube c = set[0].cubes[i];
        if ((c.tile.z & CUBE_WHOLE) == 0u && !face)
            continue;
        if (rooms_only && c.tile.w == 0u)
            continue;
        float3 q = cube_turned(c, p);
        float3 within = min(q - c.lo.xyz, c.hi.xyz - q);
        float3 inside = within + float3(CUBE_PAST_ITS_WALLS);
        float edge = min(inside.x, min(inside.y, inside.z));
        bool room = c.tile.w != 0u;
        if (room && in_a_room && any(within < -CUBE_IN_BOX))
            continue;
        float keep = 1.0;
        if (room && any(within < 0.0) && any(facing != 0.0))
        {
            if (!cube_reaches_out(set, i, p, facing, any(within < -CUBE_IN_BOX)))
                continue;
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

// Whether cube `cube` of the set has any patch.
public bool cube_has_patches(CubeSet* set, uint cube)
{
    return set[0].patches[cube * CUBE_PATCHES * 4u].w > 0.0;
}

// Patch `k` of cube `cube` (an opening of its room's, or the sun's patch on its floor): its middle, the
// ways its two sides run and their half lengths, the way it lights and, an opening's, how far it
// stands back in its wall. False where the cube has no such patch (and none after it).
public bool cube_patch(CubeSet* set, uint cube, uint k, out float3 middle, out float3 along, out float3 up, out float2 half, out float3 lights, out float depth)
{
    uint at = (cube * CUBE_PATCHES + k) * 4u;
    float4 a = set[0].patches[at];
    float4 b = set[0].patches[at + 1u];
    float4 d = set[0].patches[at + 2u];
    float4 e = set[0].patches[at + 3u];
    middle = a.xyz;
    along = b.xyz;
    up = d.xyz;
    half = float2(b.w, d.w);
    lights = e.xyz;
    depth = e.w;
    return a.w > 0.0;
}

// Whether direction `d` from cube `cube`'s point `eye` meets one of its patches that stand
// (`stands`, a bit each) from the side it lights: what it meets there (what comes in through an
// opening, the sunlit floor inside it) is the light `cube_portal_light` gives each surface from
// the patch itself, and the cube's own diffuse light leaves out (`cube_diffuse_main`).
public bool cube_through_portal(CubeSet* set, uint cube, float3 eye, float3 d, uint stands)
{
    for (uint k = 0u; k < CUBE_PATCHES; k++)
    {
        float3 middle;
        float3 along;
        float3 up;
        float2 half;
        float3 lights;
        float depth;
        if (!cube_patch(set, cube, k, middle, along, up, half, lights, depth))
            break;
        if ((stands >> k & 1u) == 0u)
            continue;
        float out_of = -dot(d, lights);
        float to = dot(eye - middle, lights);
        if (out_of <= 1e-4 || to <= 0.0)
            continue;
        // Where it meets the patch's plane, along its two sides (which may slant: the sun's).
        float3 at = eye + d * (to / out_of) - middle;
        float3 across = cross(up, along);
        float skew = max(dot(across, across), 1e-12);
        if (abs(dot(cross(up, at), across)) <= half.x * skew && abs(dot(cross(at, along), across)) <= half.y * skew)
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

// How much of the half-space over a surface facing `n` the patch of middle `c` (from the surface)
// and half sides `u` and `v` fills (a rectangle, or the sun's slanted one), by the cosine: its projected solid angle, by Lambert's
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

// The light a surface at `p` facing `n` takes from cube `c`'s patches (#417), in its diffuse
// level's units: for each, the mean of what the cube sees there from its own point (kept with its
// diffuse level, CUBE_KEPT_PORTAL: the frame and the bars of a window in it, which let nothing in;
// a patch of floor the sun does not reach, dark), times how much of the surface's half-space the
// patch fills. Nothing shades it but the horizon: a room's furniture casts no shadow in it.
// A cube sees its room from its middle and gave every wall the light's share it saw there. The
// daylight lands on what stands by the opening, the reveal, the floor under a window, the walls
// beside a door; and where the sun comes in, its patch on the floor sends back several times the
// daylight, onto the walls round it.
public float3 cube_portal_light(CubeSet* set, uint cube, Cube c, float3 p, float3 n)
{
    // Until its faces are all drawn, what it sees at a patch is not there.
    if ((c.tile.z & CUBE_WHOLE) == 0u || !cube_has_patches(set, cube))
        return float3(0.0);
    Texture2D<float4> atlas = g_sampled_images[NonUniformResourceIndex(set[0].image)];
    uint2 kept_at = c.tile.xy * CUBE_DIFFUSE_SIDE;
    uint stands = uint(atlas.Load(int3(kept_at + uint2(CUBE_KEPT_STANDS % CUBE_DIFFUSE_SIDE, CUBE_KEPT_STANDS / CUBE_DIFFUSE_SIDE), CUBE_DIFFUSE_LEVEL)).a + 0.5)
        | (uint(atlas.Load(int3(kept_at + uint2((CUBE_KEPT_STANDS + 1u) % CUBE_DIFFUSE_SIDE, (CUBE_KEPT_STANDS + 1u) / CUBE_DIFFUSE_SIDE), CUBE_DIFFUSE_LEVEL)).a + 0.5) << 8u);
    float3 light = float3(0.0);
    for (uint k = 0u; k < CUBE_PATCHES; k++)
    {
        float3 middle;
        float3 along;
        float3 up;
        float2 half;
        float3 lights;
        float depth;
        if (!cube_patch(set, cube, k, middle, along, up, half, lights, depth))
            break;
        if ((stands >> k & 1u) == 0u)
            continue;
        float3 to = middle - p;
        // From the side it lights alone.
        float before = -dot(to, lights) - depth;
        if (before + depth <= 0.0)
            continue;
        // An opening stands back in its wall: from in front of the wall, what shows of it is what
        // the hole in the wall's inner face leaves, the same rectangle `depth` nearer. From the
        // side the wall's own thickness hides the rest (the floor under a window took a fifth too
        // much). A surface in the recess itself sees it whole.
        float2 lo = -half;
        float2 hi = half;
        if (depth > 0.0 && before > 1e-3)
        {
            float2 at = float2(-dot(to, along), -dot(to, up));
            float grow = (before + depth) / before;
            lo = max(lo, at + (-half - at) * grow);
            hi = min(hi, at + (half - at) * grow);
            if (any(hi <= lo))
                continue;
        }
        float2 shown = 0.5 * (lo + hi);
        float2 sides = 0.5 * (hi - lo);
        float3 from_here = to + along * shown.x + up * shown.y;
        float away2 = dot(from_here, from_here);
        float seen;
        if (away2 > CUBE_PORTAL_FAR * dot(sides, sides))
        {
            // Far for its size: its area by the two cosines over the distance squared, within a
            // few hundredths of the polygon's light and a tenth of its cost.
            float3 d = from_here * rsqrt(away2);
            float area = 4.0 * sides.x * sides.y * length(cross(along, up));
            seen = area * max(dot(n, d), 0.0) * max(-dot(lights, d), 0.0) / away2;
        }
        else
            seen = cube_rect_seen(from_here, along * sides.x, up * sides.y, n);
        if (seen <= CUBE_PORTAL_LEAST)
            continue;
        float3 comes_in;
        for (uint channel = 0u; channel < 3u; channel++)
        {
            uint kept = CUBE_KEPT_PORTAL + 3u * k + channel;
            comes_in[channel] = atlas.Load(int3(kept_at + uint2(kept % CUBE_DIFFUSE_SIDE, kept / CUBE_DIFFUSE_SIDE), CUBE_DIFFUSE_LEVEL)).a;
        }
        light += max(comes_in, float3(0.0)) * (seen / 3.14159265);
    }
    return light;
}

float4 cube_ambient_facing(CubeSet* set, float3 p, float3 n, float3 facing, bool face, bool rooms_only)
{
    float4 rooms;
    float4 all = cube_ambient_both(set, p, n, facing, face, rooms_only, rooms);
    return rooms_only ? rooms : all;
}

// A surface's light from the cubes it is in, and in `rooms` from the rooms' among them alone
// (their mean, and how far they cover it): one look through the list for a reader that wants both,
// the rooms' light as it is and the street cubes' colour (`sun_light`, #420). With `rooms_only`
// the street cubes are not looked at, and the two are the same.
public float4 cube_ambient_both(CubeSet* set, float3 p, float3 n, float3 facing, bool face, bool rooms_only, out float4 rooms)
{
    rooms = float4(0.0);
    if (set == nullptr)
        return float4(0.0);
    uint found[CUBE_PICKED];
    float weight[CUBE_PICKED];
    float cover;
    cube_pick_among(set, p, facing, face, rooms_only, found, weight, cover);
    float3 sum = float3(0.0);
    float total = 0.0;
    float3 sum_rooms = float3(0.0);
    float total_rooms = 0.0;
    float cover_rooms = 0.0;
    for (uint k = 0u; k < CUBE_PICKED; k++)
    {
        if (found[k] >= set[0].count)
            continue;
        float w = weight[k];
        Cube c = set[0].cubes[found[k]];
        float3 light = float3(0.0);
        if ((c.tile.z & CUBE_WHOLE) != 0u)
        {
            float2 uv = (float2(c.tile.xy) + cube_in_tile(n, CUBE_DIFFUSE_LEVEL)) / float(CUBE_TILES);
            light = g_sampled_images[NonUniformResourceIndex(set[0].image)].SampleLevel(g_samplers[SAMPLER_LINEAR_CLAMP], uv, float(CUBE_DIFFUSE_LEVEL)).rgb;
            // A surface's, through the room's openings; a point in the air takes the room's own.
            if (any(facing != 0.0))
                light += cube_portal_light(set, found[k], c, p, n);
        }
        sum += w * light;
        total += w;
        if (c.tile.w != 0u)
        {
            sum_rooms += w * light;
            total_rooms += w;
            cover_rooms = max(cover_rooms, w);
        }
    }
    rooms = float4(total_rooms > 0.0 ? sum_rooms / total_rooms : float3(0.0), cover_rooms);
    return float4(total > 0.0 ? sum / total : float3(0.0), total > 0.0 ? cover : 0.0);
}
