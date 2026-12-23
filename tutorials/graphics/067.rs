//! 067 Shadow Bias
//! 수신면 깊이에서 0.02를 빼서 같은 표면의 작은 오차를 허용한다.
pub fn evaluate(x: f32) -> f32 {
    if x - 0.02 <= 0.4 {
        return 1.0;
    }
    0.0
}
