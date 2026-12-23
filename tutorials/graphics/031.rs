//! 031 시맨틱과 입출력
//! TEXCOORD0의 u를 빨강 채널로 내보낸다. WGSL 단계 간 값은 location으로 연결한다.
pub fn evaluate(x: f32) -> f32 {
    let uv = glam::Vec2::new(x, 0.5);
    uv.x
}
