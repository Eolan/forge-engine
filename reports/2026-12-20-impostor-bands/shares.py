"""D-120's step 1 (#449): the village's kinds' shares by species, from `bands.csv`
(`city-plan --village 600 --impostor-bake DIR` writes it; `forge_render::impostor::bands`).

    python shares.py bands.csv

Each figure is the share of an impostor's square, the mean over a species' individuals.
"""
import csv
import sys
from collections import defaultdict

rows = list(csv.DictReader(open(sys.argv[1], newline="")))
species = defaultdict(list)
for r in rows:
    species[r["kind"].rsplit("-", 1)[0]].append(r)


def mean(group, column):
    return sum(float(r[column]) for r in group) / len(group)


def table(title, columns):
    print(title)
    print("| species | " + " | ".join(name for name, _ in columns) + " |")
    print("|---|" + "---|" * len(columns))
    for name, group in list(species.items()) + [("all kinds", rows)]:
        print(f"| {name} | " + " | ".join(f"{mean(group, c):.2f}" for _, c in columns) + " |")
    print()


table(
    "8 rows, trees of 32 to 50 px (level 1):",
    [
        ("covered", "covered"),
        ("needed, a frame alone", "frame1_kept"),
        ("8 rows, a frame alone", "frame1_rows8"),
        ("needed, a triangle", "triangle1_kept"),
        ("8 rows, a triangle", "triangle1_rows8"),
        ("needed, a frame and its neighbours", "around1_kept"),
        ("8 rows, a frame and its neighbours", "around1_rows8"),
        ("the worst view's", "around1_rows8_worst"),
    ],
)
table(
    "The other shapes at level 1, a triangle and a frame with its neighbours:",
    [
        ("box, triangle", "triangle1_box"),
        ("hull, triangle", "triangle1_hull"),
        ("4 rows, triangle", "triangle1_rows4"),
        ("box, around", "around1_box"),
        ("hull, around", "around1_hull"),
        ("4 rows, around", "around1_rows4"),
    ],
)
table(
    "4 rows, trees of 12 to 32 px (level 3):",
    [
        ("needed, a frame alone", "frame3_kept"),
        ("4 rows, a frame alone", "frame3_rows4"),
        ("needed, a triangle", "triangle3_kept"),
        ("4 rows, a triangle", "triangle3_rows4"),
        ("needed, around", "around3_kept"),
        ("4 rows, around", "around3_rows4"),
    ],
)
table(
    "8 rows by level, a triangle:",
    [(f"level {l}", f"triangle{l}_rows8") for l in range(4)],
)
