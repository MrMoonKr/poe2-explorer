// 097 GI 캐스케이드
fn evaluate(x: f32) -> f32 {
    let far_weight = min(1.0, max(0.0, (x - 0.4) / 0.2));
    return 1.0 - 0.7 * far_weight;
}
