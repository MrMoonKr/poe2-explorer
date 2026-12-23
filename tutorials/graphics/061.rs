//! 061 Blinn–Phong
//! 법선과 하프 벡터의 내적 x를 거듭제곱해 하이라이트를 만든다.
pub fn evaluate(x: f32) -> f32 {
    f32::powf(x, 32.0)
}
