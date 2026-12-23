// 053 머티리얼 채널 패킹
fn evaluate(x: f32) -> f32 {
    let packed = u32(floor(x * 255.0 + 0.5));
    return f32(packed >> 4u) / 15.0;
}
