//! 100 GI 통합과 검증
//! 직접광 1.2와 91강의 간접광을 선형으로 더하고 한 번만 톤매핑한다.
pub fn evaluate(x: f32) -> f32 {
    let indirect = x * 0.9 * 0.5 * 0.8;
    let hdr = 1.2 + indirect;
    hdr / (1.0 + hdr)
}
