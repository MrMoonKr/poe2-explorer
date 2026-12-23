//! 011 길이와 정규화
//! 방향 (x,1)을 길이로 나누면 단위 방향이 된다.
pub fn evaluate(x: f32) -> f32 {
    let d = glam::Vec2::new(x, 1.0);
    d.x / f32::sqrt(d.x * d.x + d.y * d.y)
}
