// 059 스포트라이트
fn evaluate(x: f32) -> f32 {
    let t = min(max((x - 0.6) / 0.3, 0.0), 1.0);
    return t * t * (3.0 - 2.0 * t);
}
