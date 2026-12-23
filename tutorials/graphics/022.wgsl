// 022 인덱스 버퍼
fn evaluate(x: f32) -> f32 {
    let indices = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    return f32(indices[u32(min(floor(x * 6.0), 5.0))]);
}
