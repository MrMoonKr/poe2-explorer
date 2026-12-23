//! 042 원근 투영
//! 초점 거리 1에서 가로 위치 1인 점을 양의 전방 거리로 나눈다.
pub fn evaluate(x: f32) -> f32 {
    let distance = 1.0 + 9.0 * x;
    1.0 / distance
}
