//! 036 패딩과 정렬
//! vec3f의 크기는 12바이트지만 배열 원소 간격은 16바이트다. 패딩을 빠뜨린 누적 오차를 구한다.
pub fn evaluate(x: f32) -> f32 {
    let index = f32::floor(x * 8.0);
    index * (16.0 - 12.0)
}
