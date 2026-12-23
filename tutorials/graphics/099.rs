//! 099 SH 업스케일링
//! 두 이웃의 동일한 SH 계수를 깊이 차 x로 가중한다. 차이가 클수록 반대편 계수 1의 영향이 줄어든다.
pub fn evaluate(x: f32) -> f32 {
    let weight = f32::exp(-8.0 * x);
    (0.2 + weight) / (1.0 + weight)
}
