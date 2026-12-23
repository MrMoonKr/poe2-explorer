// 083 공유 메모리와 배리어
fn evaluate(x: f32) -> f32 {
    let left = x + 2.0 * x;
    let right = 3.0 * x + 4.0 * x;
    return left + right;
}
