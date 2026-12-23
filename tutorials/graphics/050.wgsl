// 050 밉맵과 LOD
fn evaluate(x: f32) -> f32 {
    let footprint = 1.0 + 15.0 * x;
    return log2(footprint);
}
