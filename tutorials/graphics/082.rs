//! 082 스토리지 텍스처
//! 폭 8인 이미지의 선형 번호를 행 좌표로 바꾼다. 실제 저장은 34_bake_probes.wgsl의 출력과 비교한다.
pub fn evaluate(x: f32) -> f32 {
    let pixel = (f32::min(63.0, f32::floor(x * 64.0))) as u32;
    (pixel / 8u32) as f32
}
