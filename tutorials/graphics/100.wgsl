// 100 GI 통합과 검증
fn evaluate(x: f32) -> f32 {
    let indirect = x * 0.9 * 0.5 * 0.8;
    let hdr = 1.2 + indirect;
    return hdr / (1.0 + hdr);
}
