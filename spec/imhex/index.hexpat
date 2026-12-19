// _.index.bin after decompression (the file itself is a bundle: see bundle.hexpat).
// The streamed _.index.high.bin / _.index.low.bin hold only the bundle and file lists.
// The main index has about 4.9 million files, so ImHex takes a while on it.
// Code: src/bundles/index.rs
#pragma description PoE 2 _.index.bin (decompressed)
#pragma endian little
#pragma array_limit 0x10000000
#pragma pattern_limit 0x40000000

import std.core;
import std.mem;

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

struct BundleEntry {
    s32 name_length;
    char name[name_length];    // without ".bundle.bin"
    u32 uncompressed_size;
};

struct FileEntry {
    u64 path_hash;             // Murmur64A (root dir hash 0xF42A94E69CFF42FE) or FNV-1a
    u32 bundle;
    u32 offset;                // in the decompressed bundle
    u32 size;
} [[static]];

// Where each directory's path list sits in the path bundle below.
struct DirectoryEntry {
    u64 path_hash;
    u32 offset;
    u32 size;
    u32 recursive_size;
} [[static]];

struct Index {
    s32 bundle_count;
    BundleEntry bundles[bundle_count];
    s32 file_count;
    FileEntry files[file_count];
    if ($ < std::mem::size()) {
        s32 directory_count;
        DirectoryEntry directories[directory_count];
        Bundle paths;          // compressed path lists
    }
};

Index file @ 0x00;
