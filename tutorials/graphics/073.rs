//! 073 Forward Rendering
//! 깊이 조기 제거가 없을 때 겹친 레이어마다 8개 광원을 계산하는 비용을 센다.
pub fn evaluate(x: f32) -> f32 {
    let layers = 1.0 + f32::floor(x * 7.0);
    layers * 8.0
}
