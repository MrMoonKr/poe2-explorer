// .fmt static mesh (v4, v6, v7 and v9 seen in 1.0.0.5.3).
// Code: src/parsers/model/fmt.rs
#pragma description PoE 2 .fmt static mesh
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

// Names and materials are offsets, in UTF-16 units, into `strings` at the end of the file.
struct FmtShape<auto V> {
    u32 name;
    u32 material;
    if (V < 9) u32 first_triangle;
};

struct FmtSub {
    u8 unk;
    u8 d1_count;
    u32 tag;
};

struct FmtVertexV8<auto VF> {
    float position[3];
    u8 unk[8];
    type::float16 uv[2];
    if (VF == 1) type::float16 uv2[2];
} [[static]];

struct FmtD1s {
    u8 entries[parent.subs[std::core::array_index()].d1_count * 12];
};

struct Fmt {
    u8 version;
    if (version < 9) {
        u32 triangle_count;
        u32 vertex_count;
    }
    u16 shape_count;
    u8 sub_count;
    u16 d1_total;
    u8 d3_count;
    BBox bbox;
    if (version < 9) {
        u32 vf = 0;
        if (version >= 8) {
            u32 vertex_format;
            vf = vertex_format;
        }
        FmtShape<version> shapes[shape_count];
        FmtSub subs[sub_count];
        if (vertex_count < 0x10000) u16 indices[triangle_count * 3];
        else u32 indices[triangle_count * 3];
        FmtVertexV8<vf> vertices[vertex_count];
    } else {
        Dolm geometry;
        FmtShape<version> shapes[shape_count];
        FmtSub subs[sub_count];
    }
    FmtD1s d1s[sub_count];
    u8 d3_width = version <= 2 ? 45 : version == 3 ? 70 : version <= 5 ? 78 : version == 6 ? 83 : 87;
    u8 d3s[d3_count * d3_width];
    u32 string_units;
    char16 strings[string_units];
};

Fmt file @ 0x00;
