// 011 길이와 정규화
fn evaluate(x: f32) -> f32 {
    let d = vec2f(x, 1.0);
    return d.x / sqrt(d.x * d.x + d.y * d.y);
}
