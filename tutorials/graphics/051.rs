//! 051 법선과 접선
//! 법선 (0,1)과 후보 접선 (1,x)의 내적은 제거해야 할 법선 방향 성분이다.
pub fn evaluate(x: f32) -> f32 {
    let tangent = glam::Vec2::new(1.0, x);
    tangent.y
}
