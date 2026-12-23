//! 012 내적
//! 법선이 위를 볼 때 단위 광원 방향의 y 성분은 입사각의 코사인이다.
pub fn evaluate(x: f32) -> f32 {
    let angle = x * 3.14159265;
    f32::max(f32::cos(angle), 0.0)
}
