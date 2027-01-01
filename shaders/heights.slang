// The heights seen from above as their readers see them (D-108 step 6): the static casters' highest
// point in each texel of the rings' tiles, their axis straight up, in two levels round the camera
// (`GpuHeightLevel`, `GpuHeightSet` in crates/forge-render/src/shadow_rings.rs), and a march against
// them. Two and a half dimensions: a column stands solid from its top down to the ground.
//
// Beside them, the plants' tops in one level (#418): a plant stands in no column of the heights (a
// crown is no roof), and a march goes through its crown as through something half open.
//
// The crowns as drawn (D-123): the same plants drawn from below give each texel its lowest leaf,
// and a pass closes the two into one image (`height_prepare.slang`): a crown's top and underside,
// the holes its leaf cards leave filled. A march that sets out from outside a crown reads that.
module heights;

import bindless;

public static const uint HEIGHT_LEVELS = 2;
public static const float HEIGHT_TEXELS = 2048.0;
// How far a march that starts under the heights (under an eave, a balcony) may go before what is
// over it counts, metres: out from under a ledge it sees as any other.
public static const float HEIGHT_GRACE = 1.5;

public struct HeightLevel
{
    public float2 window; // metres to add to a relative point's (z, x) for its place across the level's window
    public float2 wrap;   // metres to add to that place for its place in the wrapped image
    public float bottom;  // metres to add to a relative point's y for its height over the bottom of the range
    public float texel;   // metres
    public float width;   // metres
    public uint image;    // sampled index, or 0xFFFFFFFF: not drawn
};

public struct HeightSet
{
    public HeightLevel levels[HEIGHT_LEVELS];
    public HeightLevel crowns;  // the plants' tops (#418), one level; its image 0xFFFFFFFF: none
    public HeightLevel undersides; // the plants' undersides (D-123), that level drawn from below, which the closing reads; its image 0xFFFFFFFF: none
    public float range;         // the metres of height an image's 0 to 1 hold
    public float crown_clear;   // the share of a plant's height past CROWN_SHRUB that stands clear under its crown
    public float crown_density; // what a crown stops of the light through it: an extinction, per metre
    public float crown_through; // the share of the sun's light on a crown that leaves it towards what stands under or beside it
    public uint closed;         // the crowns closed (D-123), sampled, laid out as `crowns`: rg, a crown's top and its underside over `closed_floor`; 0xFFFFFFFF: the crowns as #418 took them
    public float closed_floor;  // metres to add to the closed crowns' values for a relative point's y
    public float* tops;         // the levels' tiles' highest points and, at HEIGHT_CEILING, the frame's ceiling near the camera; null: every direction marches its whole reach
    public float closed_density; // what a closed crown stops of the light through it, per metre (#474)
    public uint closed_pyramid;  // the closed crowns' pyramid (D-124), sampled: rg, the highest top and the lowest underside under each texel; 0xFFFFFFFF: none
    public uint pyramids[HEIGHT_LEVELS]; // the levels' pyramids of highest points (D-124), sampled; 0xFFFFFFFF: none, and a march takes its steps
};

// `HeightSet::tops`: each tile's highest point as its image holds it (HEIGHT_TOPS a level: the two
// levels', then the crowns'), then at HEIGHT_CEILING the height nothing stands over in the levels
// that reach no further than the fine one (the fine level and the crowns), relative as a march's
// origin. The wide level's tiles are read round each march (`height_ceiling`).
public static const uint HEIGHT_TOPS = 64;
public static const uint HEIGHT_CEILING = 3 * HEIGHT_TOPS;
// What the closed crowns hold where no crown stands: a top under everything, an underside over it.
public static const float CROWN_NONE = 30000.0;

// Under this share of a direction's light left, a crown has stopped it all: the march ends.
static const float CROWN_LEAST = 0.03;
// A plant no taller than this is leaves down to the ground, metres: a shrub, a hedge. A taller one
// stands clear under its crown for a share of the rest of its height (`crown_clear`): a guess,
// the plants' tops hold no underside.
static const float CROWN_SHRUB = 1.5;
// How far past a crown's top or its underside a point still counts as the crown's own, metres: a
// leaf at its surface, a twig.
static const float CROWN_OWN = 0.5;

// The top of the column `relative` stands in (relative to the camera the levels were drawn for, as
// its y), from level `l`; false where the level does not hold the point.
public bool height_in(HeightLevel l, float range, float3 relative, out float top)
{
    top = -1e30;
    if (l.image == 0xFFFFFFFFu)
        return false;
    float2 across = relative.zx + l.window;
    if (any(across < float2(l.texel)) || any(across >= float2(l.width - l.texel)))
        return false;
    float2 wrapped = frac((across + l.wrap) / l.width) * HEIGHT_TEXELS;
    int2 texel = min(int2(wrapped), int2(int(HEIGHT_TEXELS) - 1));
    top = g_sampled_images_r[NonUniformResourceIndex(l.image)].Load(int3(texel, 0)) * range - l.bottom;
    return true;
}

// The texel of level `l`'s wrapped image that holds `relative`; false where the level does not.
public bool height_texel(HeightLevel l, float3 relative, out int2 texel)
{
    texel = int2(0);
    float2 across = relative.zx + l.window;
    if (any(across < float2(l.texel)) || any(across >= float2(l.width - l.texel)))
        return false;
    float2 wrapped = frac((across + l.wrap) / l.width) * HEIGHT_TEXELS;
    texel = min(int2(wrapped), int2(int(HEIGHT_TEXELS) - 1));
    return true;
}

// The crown over `relative` as the closed crowns hold it (D-123): its top and its underside,
// relative as the point's y; false, and a span nothing stands in, where they hold none.
bool crown_in(HeightSet* set, float3 relative, out float crown_top, out float under)
{
    crown_top = -1e30;
    under = 1e30;
    int2 texel;
    if (set[0].closed == 0xFFFFFFFFu || !height_texel(set[0].crowns, relative, texel))
        return false;
    float2 span = g_sampled_images[NonUniformResourceIndex(set[0].closed)].Load(int3(texel, 0)).rg + set[0].closed_floor;
    crown_top = span.x;
    under = span.y;
    return true;
}

// The underside over `relative` (relative to the camera, as its y) from the plants' level drawn
// from below (D-123): its lowest leaf there. That level's axes across run along -z and x, and its
// depth grows downwards. Where no plant stands it is the top of the range: no underside.
public bool underside_in(HeightLevel l, float range, float3 relative, out float under)
{
    under = 1e30;
    if (l.image == 0xFFFFFFFFu)
        return false;
    float2 across = float2(-relative.z, relative.x) + l.window;
    if (any(across < float2(l.texel)) || any(across >= float2(l.width - l.texel)))
        return false;
    float2 wrapped = frac((across + l.wrap) / l.width) * HEIGHT_TEXELS;
    int2 texel = min(int2(wrapped), int2(int(HEIGHT_TEXELS) - 1));
    under = l.bottom - g_sampled_images_r[NonUniformResourceIndex(l.image)].Load(int3(texel, 0)) * range;
    return true;
}

// The top of the column `relative` stands in, from the finest level at or past `from` that holds
// it, and that level's texel; false where none does.
public bool height_over(HeightSet* set, float3 relative, uint from, out float top, out float texel)
{
    for (uint i = from; i < HEIGHT_LEVELS; i++)
    {
        if (height_in(set[0].levels[i], set[0].range, relative, top))
        {
            texel = set[0].levels[i].texel;
            return true;
        }
    }
    top = -1e30;
    texel = 1.0;
    return false;
}

// The height nothing a march from `origin` can meet within `reach` stands over, relative as the
// origin: the frame's ceiling near the camera, and the wide level's tiles the reach touches (a
// hill a kilometre off is not over a street's marches).
float height_ceiling(HeightSet* set, float3 origin, float reach)
{
    float ceiling = set[0].tops[HEIGHT_CEILING];
    HeightLevel wide = set[0].levels[HEIGHT_LEVELS - 1u];
    if (wide.image == 0xFFFFFFFFu)
        return ceiling;
    int2 slot = int2(floor(frac((origin.zx + wide.window + wide.wrap) / wide.width) * 8.0));
    int span = min(int(ceil(reach * 8.0 / wide.width)), 4);
    float top = 0.0;
    for (int y = -span; y <= span; y++)
    {
        for (int x = -span; x <= span; x++)
        {
            int2 s = (slot + int2(x, y)) & 7;
            top = max(top, set[0].tops[(HEIGHT_LEVELS - 1u) * HEIGHT_TOPS + uint(s.y) * 8u + uint(s.x)]);
        }
    }
    return max(ceiling, top * set[0].range - wide.bottom);
}

public struct HeightHit
{
    public bool blocked;
    public float3 at; // where it met them, on the open side, relative as the march's origin
    public float3 n;  // the face it met: a wall facing back along the march, or a top facing up
    public float through; // the share of the direction's light the crowns it went through let pass, up to where it ended (1: none met)
    public float3 crown;  // with `through` under 1: the top of the first crown it went into, relative as the march's origin
    public bool leafy;    // the march went through the crowns as #418 took them: it set out from one (a leaf, a twig), or they are not closed
    public uint reads;    // the cells a walk looked at (D-124); 0 for a march by steps
    public bool cut;      // a walk that ran out of reads before it ended
};

// The walk down the pyramids of highest points (D-124). A cell is 2^k fine texels a side, and the
// world's: the windows of both levels start on a tile's corner. Its widest, 64 m (a fine level's
// tile); the most cells a direction looks at.
static const int WALK_WIDEST = 8;
static const uint WALK_READS = 48u;
// The levels a pyramid holds (`PYRAMID_MIPS` in shadow_rings.rs): cells of 2 to 64 of its level's texels.
static const int PYRAMID_LEVELS = 6;

// What a level holds of the heights' highest point over the cell of 2^kl of its own texels a side
// that holds its texel `texel`: its own texel at 0, its pyramid to PYRAMID_LEVELS, the tile's kept
// highest point past that (the fine level alone is asked for it).
float walk_held(HeightSet* set, uint level, int2 texel, int kl)
{
    if (kl <= 0)
        return g_sampled_images_r[NonUniformResourceIndex(set[0].levels[level].image)].Load(int3(texel, 0));
    if (kl <= PYRAMID_LEVELS)
        return g_sampled_images_r[NonUniformResourceIndex(set[0].pyramids[level])].Load(int3(texel >> kl, kl - 1));
    return set[0].tops[level * HEIGHT_TOPS + uint(texel.y >> 8) * 8u + uint(texel.x >> 8)];
}

// The closed crowns' bound over the cell of 2^k fine texels a side that holds their texel `texel`:
// no crown's top over `crown_top`, no underside under `under`. Past the pyramid's widest cell, the
// tile's highest top alone.
void walk_crowns(HeightSet* set, int2 texel, int k, out float crown_top, out float under)
{
    if (k > PYRAMID_LEVELS)
    {
        crown_top = set[0].tops[HEIGHT_LEVELS * HEIGHT_TOPS + uint(texel.y >> 8) * 8u + uint(texel.x >> 8)] * set[0].range - set[0].crowns.bottom;
        under = -1e30;
        return;
    }
    float2 span = k <= 0
        ? g_sampled_images[NonUniformResourceIndex(set[0].closed)].Load(int3(texel, 0)).rg
        : g_sampled_images[NonUniformResourceIndex(set[0].closed_pyramid)].Load(int3(texel >> k, k - 1)).rg;
    crown_top = span.x + set[0].closed_floor;
    under = span.y + set[0].closed_floor;
}

// A march that cannot miss (D-124), for a direction that sets out from outside every crown: from
// cell to cell of the pyramids. Over a cell's highest point, and clear of its crowns, it crosses
// the cell whole and looks at a wider one where the edge crossed is a wider cell's; else it looks
// at a narrower one, and at the narrowest it has met something: the heights end it, a crown takes
// what its length there stops. Near (`fine_to`) the narrowest cell is the fine level's texel, past
// that the wide level's. It sets out at the narrowest: a wider cell round its origin holds the
// surface it stands on.
//
// It goes in fine texels on the wide level's window, whole numbers for the cells: every level's
// window starts a whole number of tiles from it.
HeightHit height_walk(HeightSet* set, float3 origin, float3 d, float reach, float fine_to, float grace, float start, HeightHit hit)
{
    HeightLevel fine_level = set[0].levels[0];
    HeightLevel wide = set[0].levels[HEIGHT_LEVELS - 1u];
    HeightLevel crown_level = set[0].crowns;
    float unit = fine_level.texel;
    bool crowns = crown_level.image != 0xFFFFFFFFu && set[0].closed != 0xFFFFFFFFu && set[0].closed_density > 0.0;
    if (wide.image == 0xFFFFFFFFu)
        return hit;
    // A point's place in fine texels on the wide window, and from there each level's own texel.
    float2 u0 = (origin.zx + wide.window) / unit;
    float2 du = d.zx / unit;
    float2 pace = max(abs(du), float2(1e-6));
    int2 fine_from = int2(round((fine_level.window - wide.window) / unit));
    int2 fine_wrap = int2(round(fine_level.wrap / unit));
    int2 crown_from = int2(round((crown_level.window - wide.window) / unit));
    int2 crown_wrap = int2(round(crown_level.wrap / unit));
    int2 wide_wrap = int2(round(wide.wrap / wide.texel));
    const int last = int(HEIGHT_TEXELS) - 2;
    const int mask = int(HEIGHT_TEXELS) - 1;
    float t = start;
    int k = 0;
    for (uint i = 0u; i < WALK_READS; i++)
    {
        hit.reads = i + 1u;
        if (t >= reach)
            return hit;
        float2 u = u0 + du * t;
        int2 iu = int2(floor(u));
        float y0 = origin.y + d.y * t;
        int2 in_fine = iu + fine_from;
        bool fine = t < fine_to && all(in_fine >= int2(1)) && all(in_fine <= int2(last));
        int narrowest = fine ? 0 : 2;
        k = max(k, narrowest);
        float top;
        if (fine)
            top = walk_held(set, 0u, (in_fine + fine_wrap) & mask, k) * set[0].range - fine_level.bottom;
        else
        {
            int2 in_wide = iu >> 2;
            if (any(in_wide < int2(1)) || any(in_wide > int2(last)))
                return hit;
            top = walk_held(set, HEIGHT_LEVELS - 1u, (in_wide + wide_wrap) & mask, k - 2) * set[0].range - wide.bottom;
        }
        // The cell, and the way out of it.
        int2 corner = (iu >> k) << k;
        int side = 1 << k;
        float2 ahead = float2(du.x > 0.0 ? float(corner.x + side) - u.x : u.x - float(corner.x), du.y > 0.0 ? float(corner.y + side) - u.y : u.y - float(corner.y)) / pace;
        float cross = min(ahead.x, ahead.y) + 0.02 * unit;
        float y1 = y0 + d.y * cross;
        float lowest = min(y0, y1);
        bool over = lowest >= top;
        if (over)
            grace = 0.0;
        if (!over && t >= grace)
        {
            // Under the cell's highest point: a narrower cell, or at the narrowest, the end.
            if (k > narrowest)
            {
                k--;
                continue;
            }
            hit.blocked = true;
            if (y0 >= top)
            {
                // Down through the cell's top: the ground, or a roof.
                float3 q = origin + d * (t + (y0 - top) / max(-d.y, 1e-6));
                hit.at = float3(q.x, top + 0.5 * unit * float(side), q.z);
            }
            else
            {
                float flat_length = length(d.xz);
                hit.n = flat_length > 0.2 ? float3(-d.x, 0.0, -d.z) / flat_length : -d;
                hit.at = origin + d * max(t - 0.04 * unit, 0.0);
            }
            return hit;
        }
        float crown_top = -1e30;
        float under = 1e30;
        int2 in_crowns = iu + crown_from;
        if (crowns && all(in_crowns >= int2(1)) && all(in_crowns <= int2(last)))
            walk_crowns(set, (in_crowns + crown_wrap) & mask, k, crown_top, under);
        if (lowest >= crown_top || max(y0, y1) <= under)
        {
            // Across, and wider where the edge crossed is a cell's of twice the side.
            int edge = ahead.x <= ahead.y ? (corner.x >> k) + (du.x > 0.0 ? 1 : 0) : (corner.y >> k) + (du.y > 0.0 ? 1 : 0);
            t += cross;
            if (k < WALK_WIDEST && (edge & 1) == 0)
                k++;
            continue;
        }
        if (k > narrowest)
        {
            k--;
            continue;
        }
        // Past the fine level's reach the narrowest cell is the wide level's texel, sixteen of the
        // closed crowns' own: its lowest underside is a trunk's foot or one low leaf's, and a
        // direction under a wood's canopy met a wall a metre thick at every trunk (#489). There
        // the crowns are read at their own texel under the middle of the way across, as a step
        // of the march read them: clear of that one, the direction goes on.
        if (narrowest > 0)
        {
            float half_way = t + 0.5 * cross;
            int2 at = int2(floor(u0 + du * half_way)) + crown_from;
            if (all(at >= int2(1)) && all(at <= int2(last)))
                walk_crowns(set, (at + crown_wrap) & mask, 0, crown_top, under);
            float y_at = origin.y + d.y * half_way;
            if (y_at >= crown_top || y_at <= under)
            {
                t += cross;
                continue;
            }
        }
        // In a crown at the narrowest cell: what its length between the underside and the top stops.
        if (hit.through >= 1.0)
            hit.crown = float3(origin.x + d.x * t, crown_top, origin.z + d.z * t);
        float inside = cross;
        if (abs(d.y) > 1e-4)
        {
            float ta = (under - y0) / d.y;
            float tb = (crown_top - y0) / d.y;
            inside = max(min(max(ta, tb), cross) - max(min(ta, tb), 0.0), 0.0);
        }
        hit.through *= exp(-set[0].closed_density * inside);
        if (hit.through < CROWN_LEAST)
        {
            hit.through = 0.0;
            return hit;
        }
        t += cross;
    }
    // It ran out of cells. That is a direction that crawls: low under a wood's canopy, where every
    // wide cell holds a trunk's foot and the way on is a metre a cell, some 40 m out of a reach
    // of 256. It has not left what it crawls through, and counts as stopped there (#491). Left
    // open, as it was, it brought the sky at the horizon, the brightest at a low sun: a house
    // front facing trees took 1.5 times a path tracer's sky at every hour, a quarter of it from
    // the lowest 5 degrees, where the path's rays all meet something (82 % of what these
    // directions brought was stopped further out, with cells enough to go on).
    hit.cut = true;
    hit.through = 0.0;
    return hit;
}

// Marches from `origin` along the unit `d` against the heights, in `steps` steps that lengthen
// with the distance out to `reach` metres, the first `jitter` (0 to 1) of a step on. A step's level
// comes from its index: the first half read the fine level where it holds them. Open while it
// stays over the heights, and past what the levels hold; it ends where it first goes under them,
// the crossing then halved four times.
//
// The steps (D-123): with `HeightSet::tops`, a march ends where it stands over everything the
// levels hold, and takes of `steps` the share its own length is of the whole reach's, in octaves:
// a steep direction's steps go to the low ones, which past 30 m met a house or a crown by chance.
//
// The crowns as drawn (D-123): a march that sets out from outside every crown meets them closed,
// between their top and their underside (`crown_in`). One that sets out from a crown, a plant's
// own leaf, goes as #418 took them, which #462 fitted the leaves' light on.
//
// On the way, the crowns (#418): a step that stands in a plant's crown, under its top and over the
// clear share of its height, stops what its length of leaves does (`crown_density`). A far step is
// long and one sample of it: the crowns then stop the share of the directions their footprint
// covers, as the frames' and the directions' average.
public HeightHit height_march(HeightSet* set, float3 origin, float3 d, float reach, uint steps, float jitter)
{
    HeightHit hit;
    hit.blocked = false;
    hit.at = origin;
    hit.n = float3(0.0, 1.0, 0.0);
    hit.through = 1.0;
    hit.crown = origin;
    hit.leafy = true;
    hit.reads = 0u;
    hit.cut = false;
    float top;
    float texel;
    if (!height_over(set, origin, 0u, top, texel))
        return hit;
    bool crowns = set[0].crowns.image != 0xFFFFFFFFu && set[0].crown_density > 0.0;
    if (crowns && set[0].closed != 0xFFFFFFFFu)
    {
        float own_top;
        float own_under;
        hit.leafy = crown_in(set, origin, own_top, own_under) && origin.y < own_top + CROWN_OWN && origin.y > own_under - CROWN_OWN;
    }
    float before = 0.0;
    float grace = origin.y < top ? max(HEIGHT_GRACE, 6.0 * texel) : 0.0;
    float first = 2.0 * texel;
    bool spread = set[0].tops != nullptr;
    uint steps_own = steps;
    float reach_own = reach;
    if (spread)
    {
        if (d.y > 1e-3)
            reach_own = min(reach, max((height_ceiling(set, origin, reach) - origin.y) / d.y, 4.0 * first));
        float share = log(max(reach_own / first, 1.0001)) / log(max(reach / first, 1.0001));
        steps_own = clamp(uint(ceil(float(steps) * share)), min(steps, 4u), steps);
    }
    float growth = pow(max(reach_own / first, 1.0), 1.0 / float(max(steps_own, 1u)));
    // Where the fine level gives way to the wide one: half the octaves out, as a count's first half.
    float fine_to = sqrt(first * reach);
    // The walk (D-124), for a direction from outside every crown; a plant's own leaves keep their steps.
    if (!hit.leafy && spread && set[0].pyramids[0] != 0xFFFFFFFFu)
        return height_walk(set, origin, d, reach_own, fine_to, grace, first * (1.0 + 0.3 * jitter), hit);
    float open_to = 0.0;
    float t = first * pow(growth, jitter);
    for (uint k = 0u; k < steps_own; k++)
    {
        float3 p = origin + d * t;
        uint level = (spread ? t < fine_to : k * 2u < steps) ? 0u : 1u;
        if (!height_over(set, p, level, top, texel))
            return hit;
        if (p.y >= top)
        {
            grace = 0.0;
            open_to = t;
            float crown_top = -1e30;
            // Under its top and over its underside: as #418 took them, the guess of a clear share
            // of the height; closed, as they are drawn (D-123). One of the two is read.
            bool inside = false;
            if (crowns && hit.leafy)
            {
                inside = height_in(set[0].crowns, set[0].range, p, crown_top) && p.y < crown_top
                    && p.y > top + set[0].crown_clear * max(crown_top - top - CROWN_SHRUB, 0.0);
            }
            else if (crowns)
            {
                float under;
                inside = crown_in(set, p, crown_top, under) && p.y < crown_top && p.y > under;
            }
            if (inside)
            {
                if (hit.through >= 1.0)
                    hit.crown = float3(p.x, crown_top, p.z);
                // A closed crown is the denser (#474): met from outside, a thin crown let twice a
                // path's sky through.
                hit.through *= exp(-(hit.leafy ? set[0].crown_density : set[0].closed_density) * (t - before));
                if (hit.through < CROWN_LEAST)
                {
                    hit.through = 0.0;
                    return hit;
                }
            }
        }
        else if (t >= grace)
        {
            float under = t;
            for (uint b = 0u; b < 4u; b++)
            {
                float middle = 0.5 * (open_to + under);
                float3 q = origin + d * middle;
                float q_top;
                float q_texel;
                if (height_over(set, q, level, q_top, q_texel) && q.y < q_top)
                {
                    under = middle;
                    top = q_top;
                    texel = q_texel;
                }
                else
                    open_to = middle;
            }
            float3 last_open = origin + d * open_to;
            float3 first_under = origin + d * under;
            hit.blocked = true;
            if (d.y < 0.0 && last_open.y >= top)
            {
                // Down through a column's top: the ground, or a roof.
                hit.at = float3(first_under.x, top + 0.5 * texel, first_under.z);
            }
            else
            {
                float2 flat = d.xz;
                float flat_length = length(flat);
                hit.n = flat_length > 0.2 ? float3(-flat.x, 0.0, -flat.y) / flat_length : -d;
                hit.at = last_open;
            }
            return hit;
        }
        before = t;
        t *= growth;
    }
    return hit;
}
