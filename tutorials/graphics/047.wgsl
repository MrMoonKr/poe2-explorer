// 047 메시 구조
fn evaluate(x: f32) -> f32 {
    let triangles = 1.0 + floor(x * 64.0);
    return triangles * 3.0 * 2.0;
}
