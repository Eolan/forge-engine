// A tree's crown as a volume of leaves for the rays (D-114, forge_render::raytrace::CrownSphere):
// spheres in a bottom-level structure of boxes, in a top-level structure of the crowns' own
// (`RtScene::crowns_tlas`, with the plants' wood beside them), which the far shadow rays alone
// trace, after the scene's, and meet as procedural candidates. The model is forestry's turbid medium (Monsi and Saeki
// 1953; ellipsoidal sub-crowns, Norman and Welles 1983): a chord s through leaves of extinction k
// lets through T = exp(-k s). No ray accumulates that: a ray that crosses a sphere takes it as an
// opaque hit at random, with the chance 1 - T, or passes on, as an alpha-tested leaf card answers
// a ray, hit or passed. A pixel's frames average to T (the shadow's denoiser and DLAA, as the
// cards' shadows), and a ray ends at the first sphere it takes.
module crowns;

// The far shadows' world as the rays that trace the crowns' structure take it in the scene's
// (#301's worlds: the top-level records' masks): everything the far shadow rays meet
// (RAY_SHADOW_FAR) but the plants' opaque stand-ins whose crowns are volumes. A far shadow ray
// takes this world and then the crowns' structure, or RAY_SHADOW_FAR alone where its loop tests
// no crown: then it meets the stand-ins, as before the volumes. So do the impostors' sun rays
// (impostor_draw.slang: one opaque ray a pixel of every far tree, which a loop over the crowns'
// boxes made 0.9 ms dearer from the air for no pop less), and the far shadow rings, drawn where
// no ray is traced.
public static const uint RAY_SHADOW_FAR_CROWNS = 32;

// A draw in [0, 1) from `seed`: the PCG hash of Jarzynski and Olano, "Hash Functions for GPU
// Rendering", JCGT 9(3), 2020, after O'Neill's PCG.
float crown_draw(uint seed)
{
    uint state = seed * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return float((word >> 22u) ^ word) * (1.0 / 4294967296.0);
}

// Whether a ray takes the sphere of leaves its candidate is. `crowns`: the spheres' table, eight
// floats each (centre, radius, extinction, the radius of its opaque core). `first`: the crown's first sphere there (the
// candidate's instance id, which a crown's record carries), `primitive` the sphere in its crown.
// `origin`, `direction`: the ray in the crown's own space (the candidate's object ray: the same
// parameter as the world's, a unit of it `length(direction)` long there), from `t_min` to `t_max`.
// The chord is measured in that space, so a plant drawn larger lets the same share through, as it
// keeps its leaves. `noise`: the ray's own draw (its pixel's and its frame's); each sphere takes
// its own from it. `t`: where the ray enters the sphere, to commit the hit at.
public bool crown_taken(float* crowns, uint first, uint primitive, float3 origin, float3 direction, float t_min, float t_max, float noise, out float t)
{
    float* s = crowns + (first + primitive) * 8u;
    float3 to = origin - float3(s[0], s[1], s[2]);
    float a = dot(direction, direction);
    float b = dot(to, direction);
    float c = dot(to, to) - s[3] * s[3];
    float disc = b * b - a * c;
    t = t_min;
    if (disc <= 0.0 || a <= 0.0)
        return false;
    float root = sqrt(disc);
    float enter = max((-b - root) / a, t_min);
    float leave = min((-b + root) / a, t_max);
    if (leave <= enter)
        return false;
    t = enter;
    // Its opaque core (a drawn crown's lumps have closed cores under their cards): any ray
    // through it is stopped.
    float core = b * b - a * (dot(to, to) - s[5] * s[5]);
    if (s[5] > 0.0 && core > 0.0)
    {
        float core_root = sqrt(core);
        if (max((-b - core_root) / a, t_min) < min((-b + core_root) / a, t_max))
            return true;
    }
    float through = exp(-s[4] * (leave - enter) * sqrt(a));
    return crown_draw(asuint(noise) ^ ((first + primitive) * 0x9E3779B9u)) >= through;
}
