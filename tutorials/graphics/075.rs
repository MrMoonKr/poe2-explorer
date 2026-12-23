//! 075 HDR와 톤매핑
//! Reinhard 곡선으로 선형 광량 0~8을 1 미만으로 압축한다.
pub fn evaluate(x: f32) -> f32 {
    let hdr = 8.0 * x;
    hdr / (1.0 + hdr)
}
