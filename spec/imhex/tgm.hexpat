// .tgm tile mesh, v9 to v15 (1.0.0.5.3 has v14 and v15; v8 and older are not covered).
// Code: src/parsers/model/tgm.rs
#pragma description PoE 2 .tgm tile mesh
#pragma endian little
#pragma array_limit 0x10000000
#pragma pattern_limit 0x10000000

import std.core;
import type.float16;

// [min x, min y, min z, max x, max y, max z]
struct BBox {
    float min[3];
    float max[3];
} [[static]];

// DOLm: the geometry block shared by .fmt (v9+), .tgm (v9+) and .smd (v3+). Code: src/parsers/model/dolm.rs
struct DolmVertex<auto VF> {
    float position[3];
    s8 normal[4];
    s8 tangent[4];
    if ((VF >> 3) & 1) type::float16 uv0[2];
    if ((VF >> 2) & 1) {
        u8 bones[4];
        u8 weights[4];
    }
    if ((VF >> 1) & 1) u8 skin_extra[4];
    if (VF & 1) type::float16 uv1[2];
    if ((VF >> 6) & 1) u8 extra6[4];
} [[static]];

struct DolmLodSize {
    u32 triangles;
    u32 vertices;
} [[static]];

struct DolmShape {
    u32 first_index;
    u32 index_count;
} [[static]];

struct DolmLod {
    u32 tris = parent.sizes[std::core::array_index()].triangles;
    u32 verts = parent.sizes[std::core::array_index()].vertices;
    DolmShape shapes[parent.shape_count];
    if (verts < 0x10000) u16 indices[tris * 3];
    else u32 indices[tris * 3];
    DolmVertex<parent.vertex_format> vertices[verts];
    if (parent.format >= 5) {
        if ((parent.vertex_format >> 6) & 1) u8 shape_extra[parent.shape_count * 36];
        u32 pair_count;
        u32 pairs[pair_count * 2];
        if (parent.format >= 6) float surface_area;
    }
};

struct Dolm {
    char magic[4];             // "DOLm"
    u16 format;
    u8 lod_count;
    u16 shape_count;
    u32 vertex_format;         // bits: 0 uv1, 1 skin extra, 2 skin, 3 uv0, 6 extra
    DolmLodSize sizes[lod_count];
    DolmLod lods[lod_count];
    if (format < 5) {
        if ((vertex_format >> 6) & 1) u8 shape_extra[shape_count * 36];
        if (format == 2 && ((vertex_format >> 6) & 1)) u8 shape_extra2[shape_count * 4];
        if (format == 4 && lod_count > 0) u8 extra4[4];
    }
};

struct TailEntry {
    u32 uint1;
    float floats[12];
    u32 uint2;
    u8 bytes[31];
};

// v9 to v14: a main mesh and a ground mesh, each a DOLm with a box per shape.
struct TgmShapeBounds<auto MAIN, auto V> {
    if (V == 9 || !MAIN) u16 ordinal;
    else u32 ordinal;
    if (V >= 12 && MAIN) u16 v12;
    BBox bbox;
};

struct TgmGeometry<auto MAIN, auto V> {
    Dolm mesh;
    TgmShapeBounds<MAIN, V> shapes[mesh.lod_count > 0 ? mesh.shape_count : 0];
};

// v15: a grid of cells; each cell points into the shared meshes after the grid.
struct CellPartHead {
    u16 mesh;
    u16 shape_count;
    u32 vertices;
    u32 indices;
    u32 first_index;
    u32 index_bytes;
    u32 vertex_format;
};

struct CellShape<auto MAIN> {
    u16 ordinal;
    if (MAIN) u32 flags;
    BBox bbox;
    u32 first_index;
    u32 indices;
};

struct Cell {
    u8 parts;                  // bit 0: main, bit 1: ground; 0 = empty cell
    if (parts != 0) {
        BBox bbox;
        u8 kind;
        u8 tail_count;
        if (parts & 1) CellPartHead main;
        if (parts & 2) CellPartHead ground;
        if (parts & 1) CellShape<true> main_shapes[main.shape_count];
        if (parts & 2) CellShape<false> ground_shapes[ground.shape_count];
        TailEntry tail[tail_count];
    }
};

struct TgmMesh {
    u8 flag;
    Dolm mesh;
};

struct Tgm {
    u8 version;
    if (version == 15) {
        u16 width;
        u16 height;
        u16 mesh_count;
        Cell cells[width * height];
        TgmMesh meshes[mesh_count];
    } else {
        BBox bbox;
        u16 shape_count;
        u16 extra_u16;
        u8 extra_u8;
        u8 tail_count;
        TgmGeometry<true, version> main;
        TgmGeometry<false, version> ground;
        TailEntry tail[tail_count];
    }
};

Tgm file @ 0x00;
