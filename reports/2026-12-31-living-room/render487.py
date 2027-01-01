# render487.py HOUR [WINDOWS [DOORS [FURNITURE]]]: D-125's option A, hand-fed, for the living room and
# the hall of the village's first house (#487's trial). Written from the pushed copies.
#   A1  reflection_pyramid.slang: what each outdoor opening of the two rooms' cubes lets in is the
#       heights' daylight on its panes (E over pi, measured with panes487.py) times what the opening
#       passes (WINDOWS for a window, DOORS for a door), the cube's own view keeping the colour.
#   A2  meshlet.slang: in a cube's faces the living room's surfaces send back less by its
#       furniture's share of the room's faces (FURNITURE; 0 for none).
# HOUR: 0.75, 0.5 or 0.95.
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-487
hour = sys.argv[1]
windows = float(sys.argv[2]) if len(sys.argv) > 2 else 0.82
doors = float(sys.argv[3]) if len(sys.argv) > 3 else 0.9
furniture = float(sys.argv[4]) if len(sys.argv) > 4 else 0.0967
K = 40600.0  # cd/m2 a unit of the resolve (0.01 read 406 at each hour)
at = {"0.75": 0, "0.5": 1, "0.95": 2}[hour]
room = {1: (3393, 5041, 1081), 2: (1949, 3707, 556), 3: (3373, 5040, 1031), 4: (1810, 3802, 545)}
hall = {0: (3668, 5128, 1211), 1: (2064, 4300, 634)}
def table(e, passes):
    return "".join("            if (j == %du) return %.6f;\n" % (j, passes * v[at] / K) for j, v in e.items())
def patch(name, pairs):
    src = io.open(S + "/" + name + ".pushed-487", encoding="utf-8", newline="").read()
    crlf = "\r\n" in src
    s = src.replace("\r\n", "\n")
    for old, new in pairs:
        if s.count(old) != 1:
            print("NOT FOUND in", name, s.count(old)); sys.exit(1)
        s = s.replace(old, new)
    return "shaders/" + name, s.replace("\n", "\r\n") if crlf else s
out = []
out.append(patch("reflection_pyramid.slang", [
("""[shader("compute")]
[numthreads(8, 8, 1)]
void cube_diffuse_main(uint3 id : SV_GroupThreadID)
""", """// TRIAL #487 (A1): the light an outdoor opening of the two rooms lets in, by hand; 0: as it is.
float trial_target(float3 eye, uint j)
{
    if (distance(eye, float3(69.91713, 1.87, -174.95161)) < 0.5)
    {
%s    }
    if (distance(eye, float3(71.775894, 3.4850001, -171.84604)) < 0.5)
    {
%s    }
    return 0.0;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void cube_diffuse_main(uint3 id : SV_GroupThreadID)
""" % (table(room, windows), table(hall, doors))),
("""        if (what >= CUBE_PATCH_SUN)
        {
            uint opening = """, """        {
            float target = what == CUBE_PATCH_OUTDOORS ? trial_target(eye, j) : 0.0;
            float now = dot(max(comes_in[j], float3(0.0)), float3(0.2126, 0.7152, 0.0722));
            if (target > 0.0 && now > 1e-7)
                comes_in[j] = max(comes_in[j], float3(0.0)) * (target / now);
        }
        if (what >= CUBE_PATCH_SUN)
        {
            uint opening = """),
]))
pairs = []
if furniture > 0.0:
    pairs.append((
"""                float4 round = cube_ambient_both(f[0].reflection_cubes, world, n, n, (f[0].options & OPTION_CUBE_FACE) != 0u, !streets && !coloured, rooms);
""", """                float4 round = cube_ambient_both(f[0].reflection_cubes, world, n, n, (f[0].options & OPTION_CUBE_FACE) != 0u, !streets && !coloured, rooms);
                // TRIAL #487 (A2): in a cube's faces, the living room's surfaces send back less by
                // its furniture's share.
                if ((f[0].options & OPTION_CUBE_FACE) != 0u && rooms.a > 0.0)
                {
                    float2 axis = float2(0.8362928, 0.548283);
                    float3 q = float3(world.x * axis.x + world.z * axis.y, world.y, world.z * axis.x - world.x * axis.y);
                    float3 c = float3(69.91713 * axis.x - 174.95161 * axis.y, 1.87, -174.95161 * axis.x - 69.91713 * axis.y);
                    if (all(abs(q - c) < float3(2.094, 1.85, 4.047)))
                        albedo *= 1.0 - %.5f * rooms.a;
                }
""" % furniture))
out.append(patch("meshlet.slang", pairs))
for path, text in out:
    io.open(path, "w", encoding="utf-8", newline="").write(text)
print("the trial is in: hour %s, windows %.2f, doors %.2f, furniture %.4f" % (hour, windows, doors, furniture))
