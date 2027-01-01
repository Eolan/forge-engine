# pathfar491.py WHAT LOW HIGH: writes shaders/meshlet.slang from the pushed copy so that the path's
# reference shows, for its rays between LOW and HIGH degrees over the horizon (#491's trial):
#   dist   how far they go before meeting something, metres (3000 for a miss), as cd/m2 over the
#          surface's albedo
#   within the share of them that meet something within LIMIT metres (406 cd/m2 for all)
import io, sys, math
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-491
what = sys.argv[1]
lo, hi = math.sin(math.radians(float(sys.argv[2]))), math.sin(math.radians(float(sys.argv[3])))
limit = float(sys.argv[4]) if len(sys.argv) > 4 else 256.0
src = io.open(S + "/meshlet.slang.pushed-491", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
a = "    for (uint i = 0u; i < NEAR_FIELD_REFERENCE_RAYS; i++)\n    {\n"
b = "        ClosestHit c = mode == GI_REFERENCE_NEAR ? trace_closest(f, ray) : trace_past_glass(f, ray);\n"
c = "    return sum / float(NEAR_FIELD_REFERENCE_RAYS);\n"
if s.count(a) != 1 or s.count(b) != 1 or s.count(c) != 1:
    print("NOT FOUND", s.count(a), s.count(b), s.count(c)); sys.exit(1)
value = "min(c.hit ? c.t : 3000.0, 3000.0) / 40600.0" if what == "dist" else "(c.hit && c.t < %.1f ? 0.01 : 0.0)" % limit
s = s.replace(a, "    float trial_sum = 0.0; // TRIAL #491\n    float trial_n = 0.0;\n" + a)
s = s.replace(b, b + "        if (d.y >= %.6f && d.y < %.6f)\n        {\n            trial_sum += %s;\n            trial_n += 1.0;\n        }\n" % (lo, hi, value))
s = s.replace(c, "    if (mode == GI_REFERENCE_PATH)\n        return float3(trial_n > 0.0 ? trial_sum / trial_n : 0.0);\n" + c)
io.open("shaders/meshlet.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in:", what, sys.argv[2], sys.argv[3], limit)
