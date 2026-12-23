//! 035 내장 함수
//! 반복 좌표의 소수 부분만 사용한다. 음수에서도 floor를 뺀다.
pub fn evaluate(x: f32) -> f32 {
    let u = x * 3.0 - 1.5;
    u - f32::floor(u)
}
