//! 010 방향 벡터
//! 시작점 (0.25,0)에서 목표 (x,1)로 향하는 변위의 가로 성분이다.
pub fn evaluate(x: f32) -> f32 {
    let d = glam::Vec2::new(x, 1.0) - glam::Vec2::new(0.25, 0.0);
    d.x
}
