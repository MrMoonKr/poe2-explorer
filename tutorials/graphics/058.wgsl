// 058 점광원
fn evaluate(x: f32) -> f32 {
    let offset = 4.0 * x;
    return 1.0 / sqrt(1.0 + offset * offset);
}
