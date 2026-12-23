// 092 다중 반사 GI
fn evaluate(x: f32) -> f32 {
    var energy = x;
    var sum = 0.0;
    for (var i = 0u; i < 6u; i++) {
        energy *= 0.5;
        sum += energy;
    }
    return sum;
}
