// 091 1회 반사 GI
fn evaluate(x: f32) -> f32 {
    let wall = x * 0.9;
    return wall * 0.5 * 0.8;
}
