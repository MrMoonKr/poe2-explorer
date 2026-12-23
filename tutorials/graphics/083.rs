//! 083 공유 메모리와 배리어
//! 네 호출의 값을 두 쌍으로 더한 뒤 합친다. 한 호출 안에서 각 단계를 순서대로 재현한다.
pub fn evaluate(x: f32) -> f32 {
    let left = x + 2.0 * x;
    let right = 3.0 * x + 4.0 * x;
    left + right
}
