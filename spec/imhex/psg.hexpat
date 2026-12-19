// .psg passive skill graph, PoE 2 layout (PoE 1 has no curvature after roots and connections).
// Code: src/dat/psg.rs
#pragma description PoE 2 .psg passive skill graph
#pragma endian little
#pragma array_limit 0x1000000
#pragma pattern_limit 0x10000000

struct Root {
    u32 node;
    u32 curvature;
};

struct Connection {
    u32 node;
    s32 orbit;
};

struct Node {
    u32 passive;               // row in PassiveSkills.datc64
    u32 orbit;                 // ring the node sits on
    u32 position;              // slot on that ring
    u32 connection_count;
    Connection connections[connection_count];
};

struct Group {
    float x;
    float y;
    u32 background_flag;
    u32 background_type;
    u8 is_proxy;
    u32 node_count;
    Node nodes[node_count];
};

struct Psg {
    u8 version;
    u8 graph_type;
    u8 orbit_count;
    u8 nodes_per_orbit[orbit_count];
    u32 root_count;
    Root roots[root_count];
    u32 group_count;
    Group groups[group_count];
};

Psg file @ 0x00;
