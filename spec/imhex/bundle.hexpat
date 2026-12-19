// *.bundle.bin: header, block sizes, Oodle-compressed blocks. ImHex shows the blocks compressed.
// Code: src/bundles/bundle.rs
#pragma description PoE 2 .bundle.bin
#pragma endian little
#pragma array_limit 0x1000000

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

Bundle file @ 0x00;
