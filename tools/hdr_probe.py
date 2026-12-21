"""Reads back light past 1 from the pictures a `PE_GRAPH_DEBUG` 12 or 13 run writes, whose colour is divided by 64.

    python -I tools/hdr_probe.py .cache/shots/emis_12

For each picture, the pixels that are not the backdrop: their count, and the largest and the 99th-percentile and
median values of the brightest channel in linear light (the sRGB undone, times 64). The tone curve is linear below
0.9, so a value up to about 57 reads back as it was drawn.
"""

import glob
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from contact_sheet import read  # noqa: E402


def linear(v):
    v /= 255.0
    return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4


def main():
    folder = sys.argv[1]
    table = [linear(float(i)) * 64.0 for i in range(256)]
    for path in sorted(glob.glob(os.path.join(folder, "*.png"))):
        if os.path.basename(path).startswith("sheet"):
            continue
        width, height, rows = read(path)
        # The backdrop is the corner's colour.
        back = rows[0][0:3]
        values = []
        for row in rows:
            for x in range(width):
                px = row[x * 3:x * 3 + 3]
                if abs(px[0] - back[0]) + abs(px[1] - back[1]) + abs(px[2] - back[2]) > 3:
                    values.append(max(table[px[0]], table[px[1]], table[px[2]]))
        if not values:
            print(f"{os.path.basename(path)}: nothing drawn")
            continue
        values.sort()
        n = len(values)
        print(f"{os.path.basename(path)}: {n} px, max {values[-1]:.2f}, p99 {values[int(n * 0.99)]:.2f}, median {values[n // 2]:.2f}")


if __name__ == "__main__":
    main()
