// 017 역전치 행렬
fn evaluate(x: f32) -> f32 {
    let scale = 1.0 + 3.0 * x;
    return 1.0 / sqrt(1.0 + scale * scale);
}
