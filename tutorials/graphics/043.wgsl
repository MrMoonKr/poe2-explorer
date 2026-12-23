// 043 클립 공간과 NDC
fn evaluate(x: f32) -> f32 {
    let ndc = (x * 4.0 - 2.0) / 2.0;
    return (1.0 - ndc) * 360.0;
}
