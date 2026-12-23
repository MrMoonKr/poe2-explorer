// 068 PCF
fn evaluate(x: f32) -> f32 {
    let depths = array<f32, 3>(0.3, 0.5, 0.7);
    var visible = 0.0;
    for (var i = 0u; i < 3u; i++) {
        if (x <= depths[i]) {
            visible += 1.0;
        }
    }
    return visible / 3.0;
}
