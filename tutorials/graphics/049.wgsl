// 049 텍스처 필터
fn evaluate(x: f32) -> f32 {
    if (x < 0.5) {
        return x;
    }
    return x - 1.0;
}
