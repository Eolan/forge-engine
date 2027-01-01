# pastfurn487.py: writes shaders/meshlet.slang from the pushed copy with the path's rays passing the
# furniture (the instances a room's cube leaves out), as often as met (#487's trial).
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-487
src = io.open(S + "/meshlet.slang.pushed-487", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
old = """    ClosestHit c = trace_closest(f, ray, false, leaves, seed);
    for (uint pane = 0u; pane < 2u && c.hit && clear_glass(candidate_row(f, c.instance, c.primitive)); pane++)
"""
new = """    ClosestHit c = trace_closest(f, ray, false, leaves, seed);
    // TRIAL #487: the furniture too (the instances a room's cube leaves out), as often as met.
    for (uint pane = 0u; pane < 12u && c.hit && (clear_glass(candidate_row(f, c.instance, c.primitive)) || (!c.mover && (f[0].instances[c.instance].flags & INSTANCE_NO_ROOM_LIGHT) != 0u)); pane++)
"""
if s.count(old) != 1:
    print("NOT FOUND", s.count(old)); sys.exit(1)
s = s.replace(old, new)
io.open("shaders/meshlet.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in: the path's rays pass the furniture")
