// 081 스토리지 버퍼
fn evaluate(x: f32) -> f32 {
    let index = u32(min(3.0, floor(x * 4.0)));
    let weights = array<f32, 4>(1.0, 0.5, 0.25, 0.125);
    return weights[index] * x;
}
