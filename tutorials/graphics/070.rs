//! 070 SSAO
//! 화면 주변 16개 표본 중 차폐된 비율을 x로 두고 남은 환경광 비율을 구한다.
pub fn evaluate(x: f32) -> f32 {
    let blocked = f32::floor(16.0 * x);
    1.0 - blocked / 16.0
}
