//! 025 프래그먼트 셰이더
//! 화면의 수평 UV로 8개의 흑백 띠를 만든다. 오른쪽 끝은 마지막 띠에 포함한다.
pub fn evaluate(x: f32) -> f32 {
    let band = f32::min(f32::floor(8.0 * x), 7.0);
    band - 2.0 * f32::floor(band / 2.0)
}
