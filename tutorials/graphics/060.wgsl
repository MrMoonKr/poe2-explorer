// 060 거리 감쇠
fn evaluate(x: f32) -> f32 {
    let r = 1.0 + 4.0 * x;
    return 1.0 / (r * r);
}
