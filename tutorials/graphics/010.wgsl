// 010 방향 벡터
fn evaluate(x: f32) -> f32 {
    let d = vec2f(x, 1.0) - vec2f(0.25, 0.0);
    return d.x;
}
