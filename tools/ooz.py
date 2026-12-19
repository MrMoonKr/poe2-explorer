"""Bundle decompression through libooz (the ooz submodule the app itself links), loaded with ctypes.

The DLL is built once from ./ooz into .cache/ooz-build with CMake and the MSVC toolchain:

    python tools/ooz.py --build

Needs the submodules checked out: git submodule update --init --recursive
Set OOZ_DLL to use a libooz.dll from somewhere else.
"""

from __future__ import annotations

import ctypes
import os
import shutil
import struct
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUILD_DIR = ROOT / ".cache" / "ooz-build"
DLL_NAME = "libooz.dll" if os.name == "nt" else "liblibooz.so"

# ooz decoders may write up to 64 bytes past the destination end (ooz/bun.h).
SAFE_SPACE = 64
HEADER = struct.Struct("<IIII I QQ II 16x")  # 60 bytes, as src/bundles/bundle.rs reads it

_lib = None


def dll_path() -> Path | None:
    if env := os.environ.get("OOZ_DLL"):
        return Path(env)
    for candidate in (BUILD_DIR / "Release" / DLL_NAME, BUILD_DIR / DLL_NAME):
        if candidate.exists():
            return candidate
    return None


def build() -> Path:
    if not (ROOT / "ooz" / "simde" / "simde" / "x86" / "sse2.h").exists():
        raise RuntimeError("ooz/simde is empty: run `git submodule update --init --recursive` first")
    cmake = shutil.which("cmake")
    if not cmake:
        raise RuntimeError("cmake is not on PATH")
    configure = [cmake, "-S", str(ROOT / "ooz"), "-B", str(BUILD_DIR), "-DOOZ_BUILD_BUN=OFF", "-DOOZ_BUILD_EXE=OFF"]
    if os.name == "nt":
        configure += ["-A", "x64"]
    subprocess.run(configure, check=True)
    subprocess.run([cmake, "--build", str(BUILD_DIR), "--config", "Release", "--target", "libooz"], check=True)
    path = dll_path()
    if not path:
        raise RuntimeError(f"the build finished but {DLL_NAME} is not under {BUILD_DIR}")
    return path


def _load():
    global _lib
    if _lib is None:
        path = dll_path()
        if not path:
            raise RuntimeError(f"{DLL_NAME} not found: run `python tools/ooz.py --build` (or set OOZ_DLL)")
        lib = ctypes.CDLL(str(path))
        fn = lib.Ooz_Decompress
        fn.restype = ctypes.c_int
        fn.argtypes = [ctypes.c_char_p, ctypes.c_int, ctypes.c_void_p, ctypes.c_size_t,
                       ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_void_p, ctypes.c_size_t,
                       ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_int]
        _lib = fn
    return _lib


def decompress_bundle(data: bytes | memoryview) -> bytes:
    """A bundle's whole content."""
    return decompress_bundle_at(data)[0]


def decompress_bundle_at(data: bytes | memoryview) -> tuple[bytes, int]:
    """A bundle's content and how many bytes of `data` the bundle took up."""
    data = memoryview(data)
    if len(data) < HEADER.size:
        raise ValueError("too short for a bundle header")
    (uncompressed, _payload, _head_payload, _encode, _unk, _uncompressed64, _payload64,
     block_count, chunk_size) = HEADER.unpack_from(data)
    sizes_end = HEADER.size + 4 * block_count
    if len(data) < sizes_end:
        raise ValueError("bundle block table runs past the data")
    block_sizes = struct.unpack_from(f"<{block_count}I", data, HEADER.size)

    decompress = _load()
    out = ctypes.create_string_buffer(uncompressed + SAFE_SPACE)
    base = ctypes.addressof(out)
    src = sizes_end
    written = 0
    for size in block_sizes:
        if src + size > len(data):
            raise ValueError("bundle block runs past the data")
        want = min(uncompressed - written, chunk_size)
        block = bytes(data[src:src + size])
        got = decompress(block, size, base + written, want, 0, 0, 0, None, 0, None, None, None, 0, 0)
        if got != want:
            raise ValueError(f"Ooz_Decompress returned {got}, expected {want}")
        written += want
        src += size
    return out.raw[:uncompressed], src


if __name__ == "__main__":
    if "--build" in sys.argv:
        print(f"built {build()}")
    else:
        print(dll_path() or f"{DLL_NAME} not built: python tools/ooz.py --build")
