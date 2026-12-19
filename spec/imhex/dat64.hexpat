// .datc64 / .datcl64 table: row count, fixed-size rows, 8 x 0xBB, then the variable data the rows point into.
// Columns are not in the file (they come from the schema), so each row is shown as bytes.
// In a row: strings are u64 offsets into `variable_data` (offset 0 = the 8 x 0xBB),
// arrays are u64 count + u64 offset, a row of another table is u128 (all 0xFE = null).
// Code: src/dat/reader.rs
#pragma description PoE 2 .datc64 table
#pragma endian little
#pragma array_limit 0x1000000
#pragma pattern_limit 0x10000000

import std.mem;

// The first 8 x 0xBB after which the rows divide evenly by the row count.
fn rows_end(u32 rows) {
    u128 start = 4;
    while (true) {
        s128 at = std::mem::find_sequence_in_range(0, start, std::mem::size(), 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB);
        if (at < 0) return std::mem::size();
        if (rows == 0 || (at - 4) % rows == 0) return at;
        start = at + 1;
    }
};

struct Row {
    u8 bytes[parent.row_length];
};

struct Dat64 {
    u32 row_count;
    u128 row_length = row_count == 0 ? 0 : (rows_end(row_count) - 4) / row_count;
    Row rows[row_count];
    u8 separator[8];
    u8 variable_data[std::mem::size() - $];
};

Dat64 file @ 0x00;
