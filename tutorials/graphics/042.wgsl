// 042 원근 투영
fn evaluate(x: f32) -> f32 {
    let distance = 1.0 + 9.0 * x;
    return 1.0 / distance;
}
