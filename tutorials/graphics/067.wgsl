// 067 Shadow Bias
fn evaluate(x: f32) -> f32 {
    if (x - 0.02 <= 0.4) {
        return 1.0;
    }
    return 0.0;
}
