// 086 복셀 그리드
fn evaluate(x: f32) -> f32 {
    let i = min(floor(4.0 * x), 3.0);
    return i + 4.0 * i + 16.0 * i;
}
