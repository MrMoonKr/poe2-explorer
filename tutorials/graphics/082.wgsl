// 082 스토리지 텍스처
fn evaluate(x: f32) -> f32 {
    let pixel = u32(min(63.0, floor(x * 64.0)));
    return f32(pixel / 8u);
}
