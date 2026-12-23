//! 026 렌더 파이프라인
//! 일반 깊이에서 Less 비교를 모사한다. 기존 깊이는 0.5다.
pub fn evaluate(x: f32) -> f32 {
    if x < 0.5 {
        return 1.0;
    }
    0.0
}
