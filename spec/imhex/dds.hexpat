// .dds texture and PoE 2's .dds.header stub (28-byte streaming prefix, then a DDS with only the smallest mips).
// Code: src/pob_tree/dds.rs, dds_payload in src/ui/content_view.rs
#pragma description PoE 2 .dds / .dds.header texture
#pragma endian little

import std.mem;

// The .dds.header prefix. Values from 1.0.0.5.3 stubs: version 3, then the full texture's size and mip count.
struct StreamPrefix {
    u32 version;
    u32 width;
    u32 height;
    u32 mip_count;
    u32 unk1;
    u32 dds_size;              // bytes from "DDS " to the end of this file
    u32 unk2;
};

struct PixelFormat {
    u32 size;
    u32 flags;
    char fourcc[4];            // DXT1, DXT5, ATI2, DX10, ...
    u32 rgb_bit_count;
    u32 r_mask;
    u32 g_mask;
    u32 b_mask;
    u32 a_mask;
};

struct Dx10Header {
    u32 dxgi_format;
    u32 resource_dimension;
    u32 misc_flag;
    u32 array_size;
    u32 misc_flags2;
};

struct DdsHeader {
    char magic[4];             // "DDS "
    u32 size;
    u32 flags;
    u32 height;
    u32 width;
    u32 pitch_or_linear_size;
    u32 depth;
    u32 mip_count;
    u32 reserved1[11];
    PixelFormat format;
    u32 caps[4];
    u32 reserved2;
    if (format.fourcc == "DX10") Dx10Header dx10;
};

struct Dds {
    s128 dds_at = std::mem::find_sequence_in_range(0, 0, 64, 'D', 'D', 'S', ' ');
    if (dds_at == 28) StreamPrefix prefix;
    else if (dds_at > 0) u8 prefix_bytes[dds_at];
    DdsHeader header;
    u8 mips[std::mem::size() - $];   // largest mip first
};

Dds file @ 0x00;
