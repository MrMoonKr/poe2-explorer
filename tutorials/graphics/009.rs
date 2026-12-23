//! 009 스칼라와 벡터
//! 벡터 (x, 0.5)의 두 성분을 스칼라 3으로 늘린 후 가로 성분을 읽는다.
pub fn evaluate(x: f32) -> f32 {
    let v = glam::Vec2::new(x, 0.5);
    v.x * 3.0
}
