// 048 UV 매핑
fn evaluate(x: f32) -> f32 {
    let u = x * 2.0;
    return u - floor(u);
}
