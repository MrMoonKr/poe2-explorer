// 019 장치와 큐
fn evaluate(x: f32) -> f32 {
    let count = 1.0 + floor(128.0 * x);
    return ceil(count / 64.0);
}
