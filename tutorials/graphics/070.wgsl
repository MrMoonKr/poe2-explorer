// 070 SSAO
fn evaluate(x: f32) -> f32 {
    let blocked = floor(16.0 * x);
    return 1.0 - blocked / 16.0;
}
