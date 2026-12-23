// 052 노멀 맵과 TBN
fn evaluate(x: f32) -> f32 {
    let t = 2.0 * x - 1.0;
    return sqrt(max(0.0, 1.0 - t * t));
}
