// 025 프래그먼트 셰이더
fn evaluate(x: f32) -> f32 {
    let band = min(floor(8.0 * x), 7.0);
    return band - 2.0 * floor(band / 2.0);
}
