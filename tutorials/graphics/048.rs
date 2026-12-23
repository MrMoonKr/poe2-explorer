//! 048 UV 매핑
//! 수평 UV를 두 번 반복해 타일 내부 좌표를 구한다.
pub fn evaluate(x: f32) -> f32 {
    let u = x * 2.0;
    u - f32::floor(u)
}
