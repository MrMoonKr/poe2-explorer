// 069 캐스케이드 그림자
fn evaluate(x: f32) -> f32 {
    if (x < 0.2) {
        return 0.0;
    }
    if (x < 0.6) {
        return 1.0;
    }
    return 2.0;
}
