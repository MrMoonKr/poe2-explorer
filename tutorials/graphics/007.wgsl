// 007 프레임 시간
fn evaluate(x: f32) -> f32 {
    let ms = 5.0 + 20.0 * x;
    return 1000.0 / ms;
}
