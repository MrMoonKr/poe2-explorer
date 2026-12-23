// 054 스키닝
fn evaluate(x: f32) -> f32 {
    let weight_a = 1.0 - x;
    return weight_a * (-1.0) + 3.0 * x;
}
