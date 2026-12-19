// .smd skinned mesh (v1 to v3 seen in 1.0.0.5.3).
// Code: src/parsers/model/smd.rs
#pragma description PoE 2 .smd skinned mesh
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

struct Utf16Name {
    u32 length = parent.name_lengths[std::core::array_index()];
    char16 text[length / 2];
};

// v1 and v2 geometry: one mesh with a fixed vertex layout.
struct SmdVertexV2<auto VF> {
    float position[3];
    s8 normal[4];
    s8 tangent[4];
    type::float16 uv0[2];
    u8 bones[4];
    u8 weights[4];
    if ((VF >> 1) & 1) u8 skin_extra[4];
    if (VF & 1) type::float16 uv1[2];
} [[static]];

struct SmdShapeV2 {
    u32 name_bytes;
    u32 first_triangle;
};

struct SmdShapeNameV2 {
    char16 text[parent.shapes[std::core::array_index()].name_bytes / 2];
};

// Physics tail: collision ellipsoids and spheres, and the vertices they move.
struct Ellipsoid<auto V> {
    float values[15];
    u32 unk;
    if (V >= 3) {
        u32 name_bytes;
        char16 name[name_bytes / 2];
    }
};

struct Sphere<auto V> {
    float centre[3];
    float radius;
    u32 unk;
    if (V >= 3) {
        u32 name_bytes;
        char16 name[name_bytes / 2];
    }
};

struct SphereLink {
    u32 sphere0;
    u32 sphere1;
};

struct SkinnedVertex {
    float position[3];
    u32 unk1[4];
    float unk2[4];
};

// Tail version 2.
struct SmdTail2<auto V> {
    u32 ellipsoid_count;
    u32 skinned_count;
    u32 refs1_count;
    u32 refs2_count;
    SkinnedVertex skinned[skinned_count];
    u32 refs1[refs1_count];
    Ellipsoid<V> ellipsoids[ellipsoid_count];
    u32 refs2[refs2_count];
};

// Tail versions 3 and 4: the same counts, with the skinned vertices moved.
struct SmdTail34<auto V, auto T> {
    u32 ellipsoid_count;
    u32 sphere_count;
    u32 link_count;
    u32 t3_count;
    u32 skinned_count;
    u32 refs1_count;
    u32 refs2_count;
    if (T == 4) {
        SkinnedVertex skinned[skinned_count];
        u32 refs1[refs1_count];
    }
    Ellipsoid<V> ellipsoids[ellipsoid_count];
    Sphere<V> spheres[sphere_count];
    SphereLink links[link_count];
    if (T == 3) {
        SkinnedVertex skinned[skinned_count];
        u32 refs1[refs1_count];
    }
    u32 refs2[refs2_count];
};

struct Smd {
    u8 version;
    if (version < 3) {
        u32 triangle_count;
        u32 vertex_count;
        u8 vertex_format;
        u16 shape_count;
        u32 name_bytes;
        BBox bbox;
        if (version == 2) u32 unk;
        SmdShapeV2 shapes[shape_count];
        SmdShapeNameV2 shape_names[shape_count];
        if (vertex_count < 0x10000) u16 indices[triangle_count * 3];
        else u32 indices[triangle_count * 3];
        SmdVertexV2<vertex_format> vertices[vertex_count];
    } else {
        u8 vertex_format;
        u16 shape_count;
        u32 name_bytes;
        BBox bbox;
        Dolm geometry;
        u32 name_lengths[shape_count];
        Utf16Name shape_names[shape_count];
    }
    u32 tail_version;
    if (tail_version == 2) SmdTail2<version> physics;
    else SmdTail34<version, tail_version> physics;
};

Smd file @ 0x00;
