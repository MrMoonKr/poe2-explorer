// 073 Forward Rendering
fn evaluate(x: f32) -> f32 {
    let layers = 1.0 + floor(x * 7.0);
    return layers * 8.0;
}
