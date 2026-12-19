// .tdt tile data: the header (v5+; 1.0.0.5.3 has v14 and v15). The sub-tile records after it are left as bytes.
// Every string is a u32 offset, in UTF-16 units, into `strings`; ImHex shows the string it names.
// Code: src/parsers/tdt.rs
#pragma description PoE 2 .tdt tile data
#pragma endian little

import std.mem;
import std.string;

// The ASCII text of the zero-terminated UTF-16 string at `address`; used to show what a string-table reference names.
fn utf16_at(u128 address) {
    str s = "";
    u128 at = address;
    while (at + 1 < std::mem::size()) {
        u16 c = std::mem::read_unsigned(at, 2);
        if (c == 0) break;
        s = s + char(c < 0x80 ? c : '?');
        at = at + 2;
    }
    return s;
};

fn str_ref(u32 offset) {
    return utf16_at(8 + offset * 2);
};

using StrRef = u32 [[format("str_ref")]];

fn names_base_tile(u128 at) {
    return std::string::ends_with(std::string::to_lower(utf16_at(8 + std::mem::read_unsigned(at, 4) * 2)), ".tdt");
};

struct Layout {
    StrRef tag;
    StrRef edges[4];           // .et of each side, empty where none
    u8 size[2];                // width, height in tiles
};

struct Tdt {
    u32 version;
    u32 string_units;
    char16 strings[string_units];
    if (names_base_tile($)) {
        // A tile that copies another .tdt and replaces parts of it.
        StrRef base;
        u8 flags;              // 1: own graphics, 8: own tag, edges and size
        if (flags & 1) StrRef tgt;
        if (flags & 8) Layout layout;
    } else {
        if (version >= 7) StrRef unk;
        StrRef tgt;            // one .tgt, or several joined by ';'
        Layout layout;
    }
    u8 body[std::mem::size() - $];
};

Tdt file @ 0x00;
