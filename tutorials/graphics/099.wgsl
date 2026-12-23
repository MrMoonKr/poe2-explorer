// 099 SH 업스케일링
fn evaluate(x: f32) -> f32 {
    let weight = exp(-8.0 * x);
    return (0.2 + weight) / (1.0 + weight);
}
