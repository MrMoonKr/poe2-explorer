//! 019 장치와 큐
//! 작업량 x에 따라 1~129개 입력을 만든다고 가정하고 64개씩 묶을 그룹 수를 계산한다.
pub fn evaluate(x: f32) -> f32 {
    let count = 1.0 + f32::floor(128.0 * x);
    f32::ceil(count / 64.0)
}
