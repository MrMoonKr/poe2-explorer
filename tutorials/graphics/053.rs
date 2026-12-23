//! 053 머티리얼 채널 패킹
//! 8비트 값의 위쪽 4비트에 저장한 거칠기를 분리해 정규화한다.
pub fn evaluate(x: f32) -> f32 {
    let packed = (f32::floor(x * 255.0 + 0.5)) as u32;
    ((packed >> 4u32) as f32) / 15.0
}
