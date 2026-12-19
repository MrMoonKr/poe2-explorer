// .ast skeleton and animations (v6 to v12 seen in 1.0.0.5.3).
// From v8 the animation tracks sit in an Oodle bundle at the end; ImHex shows it compressed.
// Code: src/parsers/model/ast.rs
#pragma description PoE 2 .ast skeleton
#pragma endian little
#pragma array_limit 0x10000000
#pragma pattern_limit 0x10000000

import std.core;

// Oodle-compressed bundle, as in *.bundle.bin, a compressed _.index.bin and the end of an .ast v8+.
// ImHex cannot decompress the blocks; they are shown as raw bytes.
struct BundleBlock {
    u8 data[parent.block_sizes[std::core::array_index()]];
};

struct Bundle {
    u32 uncompressed_size;
    u32 payload_size;
    u32 head_size;
    u32 first_file_encode;
    u32 unk10;
    u64 uncompressed_size_64;
    u64 payload_size_64;
    u32 block_count;
    u32 block_size;            // decompressed size of every block but the last
    u8 unk28[16];
    u32 block_sizes[block_count];
    BundleBlock blocks[block_count];
};

struct Bone<auto V> {
    u8 sibling;                // 255 = none
    u8 child;                  // 255 = none
    float transform[16];       // 4x4, row vectors, translation in the last row
    u8 name_length;
    if (V >= 8) u8 unk;
    char name[name_length];
};

struct Light<auto V> {
    u8 name_length;
    u8 unk1[51];
    if (V >= 7) u8 unk2[4];
    if (V >= 9) u8 unk3[4];
    char name[name_length];
};

struct Key4 { float values[4]; };
struct Key5 { float values[5]; };

struct Track<auto V> {
    u8 unk1;
    u32 bone;
    u32 scale_count;
    u32 rotation_count;
    u32 position_count;
    u32 unk2_count;
    u32 unk3_count;
    u32 unk4_count;
    if (V >= 10) u32 unk5;
    Key4 scales[scale_count];
    Key5 rotations[rotation_count];
    Key4 positions[position_count];
    Key4 unk2s[unk2_count];
    Key5 unk3s[unk3_count];
    Key4 unk4s[unk4_count];
};

struct Animation<auto V> {
    u8 track_count;
    u8 unk1;
    u8 framerate;
    u8 unk2;
    if (V >= 10) u8 unk3;
    u8 name_length;
    if (V >= 11) u8 parent_name_length;
    if (V >= 8) {
        u32 data_offset;       // into the decompressed bundle at the end
        u32 data_length;
    }
    char name[name_length];
    if (V >= 11) char parent_name[parent_name_length];
    if (V < 8) Track<V> tracks[track_count];
};

struct Ast {
    u8 version;
    u8 bone_count;
    u8 unk1;
    u16 animation_count;
    u8 unk3;
    u8 unk4;
    u8 light_count;
    Bone<version> bones[bone_count];
    Light<version> lights[light_count];
    Animation<version> animations[animation_count];
    if (version >= 8) Bundle track_bundle;
};

Ast file @ 0x00;
