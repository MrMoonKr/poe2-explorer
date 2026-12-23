// 035 내장 함수
fn evaluate(x: f32) -> f32 {
    let u = x * 3.0 - 1.5;
    return u - floor(u);
}
