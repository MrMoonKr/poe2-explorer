// 075 HDR와 톤매핑
fn evaluate(x: f32) -> f32 {
    let hdr = 8.0 * x;
    return hdr / (1.0 + hdr);
}
