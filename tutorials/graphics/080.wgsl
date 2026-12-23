// 080 워크그룹
fn evaluate(x: f32) -> f32 {
    let index = u32(x * 128.0);
    return f32(index % 64u);
}
