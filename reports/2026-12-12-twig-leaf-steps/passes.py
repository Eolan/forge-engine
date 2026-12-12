"""Medians of the per-pass GPU times of measure.sh's logs.

    python passes.py OUT VIEW MODE [MODE...]   # one table a view: the passes over 0.05 ms in any mode
"""
import glob, re, statistics, sys

def read(path):
    text = re.sub(r'\x1b\[[0-9;]*m', '', open(path, encoding='utf-8', errors='replace').read())
    m = re.search(r'gpu: ([0-9.]+) ms per frame over \d+ frames: (.*)', text)
    if not m:
        return None
    passes = {'frame': float(m.group(1))}
    total = 0.0
    for part in m.group(2).split(', '):
        k = part.rsplit(' ', 1)
        if len(k) == 2:
            try:
                passes[k[0]] = float(k[1])
                total += float(k[1])
            except ValueError:
                pass
    passes['the passes summed'] = total
    passes['geometry (all)'] = sum(v for k, v in passes.items() if k.startswith('geometry/'))
    passes['shadow (all)'] = sum(v for k, v in passes.items() if k.startswith('shadow/'))
    passes['gi (all)'] = sum(v for k, v in passes.items() if k.startswith('gi/'))
    t = re.findall(r'([0-9.]+) M tris', text)
    if t:
        passes['drawn M tris'] = float(t[-1])
    return passes

out, views, modes = sys.argv[1], sys.argv[2].split(), sys.argv[3:]
least = float(__import__('os').environ.get('LEAST', '0.05'))
for view in views:
    med = {}
    for mode in modes:
        runs = [r for r in (read(p) for p in sorted(glob.glob(f'{out}/{view}-{mode}-*.log'))) if r]
        keys = set().union(*runs) if runs else set()
        med[mode] = {k: statistics.median(r.get(k, 0.0) for r in runs) for k in keys}
        med[mode]['runs'] = len(runs)
    keys = sorted(set().union(*[m.keys() for m in med.values()]), key=lambda k: -max(m.get(k, 0) for m in med.values()))
    print(f'== {view}: ' + ' | '.join(modes))
    for k in keys:
        vals = [med[m].get(k, 0.0) for m in modes]
        if k in ('frame', 'drawn M tris', 'runs', 'the passes summed', 'geometry (all)', 'shadow (all)', 'gi (all)') or max(vals) - min(vals) >= least:
            print(f'  {k:48s} ' + '  '.join(f'{v:8.3f}' for v in vals) + (f'   {vals[-1] - vals[0]:+.3f}' if len(vals) > 1 else ''))
