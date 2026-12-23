// 072 전체 화면 삼각형
fn evaluate(x: f32) -> f32 {
    let clip = 4.0 * x - 1.0;
    return (clip + 1.0) * 0.5;
}
