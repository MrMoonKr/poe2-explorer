//! 027 Uniform과 Bind Group
//! 모든 샘플에 공통 노출 배율 1.5를 적용한다. 여기서는 상수로 두고 실제 바인딩은 05_uniform.rs에서 확인한다.
pub fn evaluate(x: f32) -> f32 {
    let exposure = 1.5;
    x * exposure
}
