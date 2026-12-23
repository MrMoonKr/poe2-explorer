//! 097 GI 캐스케이드
//! 거리 0.4~0.6에서 근거리 조도 1과 원거리 조도 0.3을 혼합한다.
pub fn evaluate(x: f32) -> f32 {
    let far_weight = f32::min(1.0, f32::max(0.0, (x - 0.4) / 0.2));
    1.0 - 0.7 * far_weight
}
