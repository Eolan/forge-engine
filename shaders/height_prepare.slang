// The heights' levels made ready for their marches (D-123, `heights.slang`), where their tiles were
// drawn this frame.
//
// The crowns closed (`close_main`): a plant's top, drawn from above, and its underside, drawn from
// below, hold in each texel its highest and its lowest leaf. A crown's leaf cards leave holes in
// both, which the sky came through, and where one card stands alone the two nearly meet. Between
// two texels of a tree's crown that face each other across a point, the crown runs on at their
// mean: a hole is filled and a thin place thickened, and the crown's outline stays as it is drawn.
// Written as one image a march reads once a step: a crown's top and its underside, in metres over
// `HeightSet::closed_floor`.
//
// The highest points (`tops_main`, `ceiling_main`): each tile's highest texel, and from them the
// height nothing stands over near the camera, at which a march going up can end.
import bindless;
import heights;

struct Push
{
    HeightSet* set;
    float2 origin;     // close: the middle of the rectangle's first texel, relative as a march's origin: its x and z
    uint2 size;        // close: the rectangle's texels along x and z; the pyramids: x, the pyramid's level
    uint output_image; // close: storage (rg16f), the closed crowns
    uint level;        // tops: 0 and 1, the heights' levels; 2, the crowns
    uint2 slot;        // tops: the first tile's slot in the level's image
    uint2 tiles;       // tops: tiles across and down
};

[[vk::push_constant]]
Push push;

// How far each way a crown's texels are looked for across a point, metres (four texels at least).
static const float CROWN_CLOSED = 0.75;
// A plant this tall over the ground under it is a tree, whose crown closes, metres: a hedge and a
// row of shrubs keep the gaps between them.
static const float CROWN_TREE = 3.0;
// Texels along a tile of a level's image (`TILE_TEXELS` in shadow_rings.rs).
static const uint TILE = 256;

[shader("compute")]
[numthreads(8, 8, 1)]
void close_main(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= push.size))
        return;
    HeightSet* set = push.set;
    HeightLevel l = set[0].crowns;
    float3 p = float3(push.origin.x + float(id.x) * l.texel, 0.0, push.origin.y + float(id.y) * l.texel);
    int2 texel;
    if (!height_texel(l, p, texel))
        return;
    float2 span = float2(-CROWN_NONE, CROWN_NONE);
    float crown_top;
    if (height_in(l, set[0].range, p, crown_top))
    {
        float under = 1e30;
        underside_in(set[0].undersides, set[0].range, p, under);
        float ground;
        float ground_texel;
        if (height_over(set, p, 0u, ground, ground_texel))
        {
            float r = max(4.0 * l.texel, CROWN_CLOSED);
            float least = ground + CROWN_TREE;
            for (uint axis = 0u; axis < 2u; axis++)
            {
                float3 across = axis == 0u ? float3(r, 0.0, 0.0) : float3(0.0, 0.0, r);
                float top_a;
                float top_b;
                if (!height_in(l, set[0].range, p + across, top_a) || top_a <= least
                    || !height_in(l, set[0].range, p - across, top_b) || top_b <= least)
                    continue;
                crown_top = max(crown_top, 0.5 * (top_a + top_b));
                float under_a;
                float under_b;
                if (underside_in(set[0].undersides, set[0].range, p + across, under_a)
                    && underside_in(set[0].undersides, set[0].range, p - across, under_b))
                    under = min(under, 0.5 * (under_a + under_b));
            }
        }
        span = clamp(float2(crown_top, under) - set[0].closed_floor, -CROWN_NONE, CROWN_NONE);
    }
    g_storage_images_rg16f[NonUniformResourceIndex(push.output_image)][texel] = span;
}

groupshared float g_tile_top[256];

// One workgroup a tile: its threads take a sixteenth of its side each way, and the first one the
// highest of theirs.
[shader("compute")]
[numthreads(16, 16, 1)]
void tops_main(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID, uint index : SV_GroupIndex)
{
    HeightSet* set = push.set;
    uint image = push.level < HEIGHT_LEVELS ? set[0].levels[push.level].image : set[0].crowns.image;
    uint2 tile = push.slot + group.xy;
    float top = 0.0;
    if (image != 0xFFFFFFFFu && all(group.xy < push.tiles))
    {
        uint2 first = tile * TILE + thread.xy * (TILE / 16u);
        for (uint y = 0u; y < TILE / 16u; y++)
            for (uint x = 0u; x < TILE / 16u; x++)
                top = max(top, g_sampled_images_r[NonUniformResourceIndex(image)].Load(int3(int2(first + uint2(x, y)), 0)));
    }
    g_tile_top[index] = top;
    GroupMemoryBarrierWithGroupSync();
    if (index != 0u || image == 0xFFFFFFFFu || any(group.xy >= push.tiles))
        return;
    for (uint i = 1u; i < 256u; i++)
        top = max(top, g_tile_top[i]);
    set[0].tops[push.level * HEIGHT_TOPS + tile.y * 8u + tile.x] = top;
}

// The pyramids of highest points (D-124), which a march walks down so as not to miss what stands
// in its way. One thread a pyramid texel of level `push.size.x`, over the tiles from `push.slot`:
// the highest of the level's own texels under it, read straight from the level so that no pyramid
// level waits on another. A tile is 128 pyramid texels a side at level 0 and 4 at level 5.
[shader("compute")]
[numthreads(8, 8, 1)]
void pyramid_main(uint3 id : SV_DispatchThreadID)
{
    HeightSet* set = push.set;
    uint mip = push.size.x;
    uint side = TILE >> (mip + 1u);
    uint image = set[0].levels[min(push.level, HEIGHT_LEVELS - 1u)].image;
    if (any(id.xy >= push.tiles * side) || image == 0xFFFFFFFFu)
        return;
    uint2 texel = push.slot * side + id.xy;
    uint span = 2u << mip;
    uint2 first = texel * span;
    float top = 0.0;
    for (uint y = 0u; y < span; y++)
        for (uint x = 0u; x < span; x++)
            top = max(top, g_sampled_images_r[NonUniformResourceIndex(image)].Load(int3(int2(first + uint2(x, y)), 0)));
    g_storage_images_r32f[NonUniformResourceIndex(push.output_image)][texel] = top;
}

// The closed crowns' pyramid: the highest top and the lowest underside of the closed crowns'
// texels under each of its own.
[shader("compute")]
[numthreads(8, 8, 1)]
void crown_pyramid_main(uint3 id : SV_DispatchThreadID)
{
    HeightSet* set = push.set;
    uint mip = push.size.x;
    uint side = TILE >> (mip + 1u);
    if (any(id.xy >= push.tiles * side) || set[0].closed == 0xFFFFFFFFu)
        return;
    uint2 texel = push.slot * side + id.xy;
    uint span = 2u << mip;
    uint2 first = texel * span;
    float2 bound = float2(-CROWN_NONE, CROWN_NONE);
    for (uint y = 0u; y < span; y++)
    {
        for (uint x = 0u; x < span; x++)
        {
            float2 crown = g_sampled_images[NonUniformResourceIndex(set[0].closed)].Load(int3(int2(first + uint2(x, y)), 0)).rg;
            bound = float2(max(bound.x, crown.x), min(bound.y, crown.y));
        }
    }
    g_storage_images_rg16f[NonUniformResourceIndex(push.output_image)][texel] = bound;
}

// The frame's ceiling near the camera from the tiles' highest points: what the levels that reach
// no further than the fine one hold (the wide level's tiles are read round each march,
// `height_ceiling`), as this frame's camera reads their heights.
[shader("compute")]
[numthreads(1, 1, 1)]
void ceiling_main()
{
    HeightSet* set = push.set;
    float ceiling = -1e30;
    for (uint level = 0u; level <= HEIGHT_LEVELS; level++)
    {
        if (level == HEIGHT_LEVELS - 1u)
            continue;
        HeightLevel l = set[0].crowns;
        if (level < HEIGHT_LEVELS)
            l = set[0].levels[level];
        if (l.image == 0xFFFFFFFFu)
            continue;
        float top = 0.0;
        for (uint i = 0u; i < HEIGHT_TOPS; i++)
            top = max(top, set[0].tops[level * HEIGHT_TOPS + i]);
        ceiling = max(ceiling, top * set[0].range - l.bottom);
    }
    set[0].tops[HEIGHT_CEILING] = ceiling;
}
