// 071 렌더 타깃
fn evaluate(x: f32) -> f32 {
    let hdr = x * 4.0;
    return hdr - min(hdr, 1.0);
}
