//! 071 렌더 타깃
//! 선형 HDR 0~4를 UNORM에 저장하면서 잃는 초과분을 측정한다.
pub fn evaluate(x: f32) -> f32 {
    let hdr = x * 4.0;
    hdr - f32::min(hdr, 1.0)
}
