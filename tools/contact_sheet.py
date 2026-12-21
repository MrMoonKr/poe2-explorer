"""Put the frames of each effect the offscreen render kept side by side, one picture an effect.

    python tools/contact_sheet.py [folder]       # default .cache/shots

Reads <name>_<ms>.png and writes sheet_<name>.png beside them, the frames left to right in time.
Plain Python: no imaging library is needed.
"""

import glob
import os
import struct
import sys
import zlib


def read(path):
    data = open(path, "rb").read()
    at, width, height, kind, idat = 8, 0, 0, 2, b""
    while at < len(data):
        n = struct.unpack(">I", data[at:at + 4])[0]
        tag, chunk = data[at + 4:at + 8], data[at + 8:at + 8 + n]
        at += 12 + n
        if tag == b"IHDR":
            width, height, _, kind = struct.unpack(">IIBB", chunk[:10])
        elif tag == b"IDAT":
            idat += chunk
    raw = zlib.decompress(idat)
    bpp = 4 if kind == 6 else 3
    stride = width * bpp
    rows, prev, i = [], bytearray(stride), 0
    for _ in range(height):
        f = raw[i]
        i += 1
        line = bytearray(raw[i:i + stride])
        i += stride
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if f == 1:
                line[x] = (line[x] + a) & 255
            elif f == 2:
                line[x] = (line[x] + b) & 255
            elif f == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(v for k in range(width) for v in line[k * bpp:k * bpp + 3]))
        prev = line
    return width, height, rows


def write(path, width, height, rows):
    def chunk(tag, body):
        return struct.pack(">I", len(body)) + tag + body + struct.pack(">I", zlib.crc32(tag + body) & 0xFFFFFFFF)

    raw = b"".join(b"\0" + r for r in rows)
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    open(path, "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def main():
    folder = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), ".cache", "shots")
    frames = glob.glob(os.path.join(folder, "*_[0-9][0-9][0-9][0-9].png"))
    for name in sorted({f.rsplit("_", 1)[0] for f in frames if not os.path.basename(f).startswith("sheet_")}):
        pics = [read(f) for f in sorted(glob.glob(name + "_[0-9][0-9][0-9][0-9].png"))]
        width, height = pics[0][0], pics[0][1]
        rows = [b"".join(p[2][y] for p in pics) for y in range(height)]
        out = os.path.join(folder, "sheet_" + os.path.basename(name) + ".png")
        write(out, width * len(pics), height, rows)
        print(out, len(pics), "frames")


if __name__ == "__main__":
    main()
