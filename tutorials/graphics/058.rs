//! 058 점광원
//! 표면 위 높이 1에서 가로로 이동하는 점광원의 입사 코사인을 계산한다.
pub fn evaluate(x: f32) -> f32 {
    let offset = 4.0 * x;
    1.0 / f32::sqrt(1.0 + offset * offset)
}
