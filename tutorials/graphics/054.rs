//! 054 스키닝
//! 두 관절이 같은 점을 각각 −1과 3으로 이동시킨다. 두 번째 관절의 가중치는 x다.
pub fn evaluate(x: f32) -> f32 {
    let weight_a = 1.0 - x;
    weight_a * (-1.0) + 3.0 * x
}
