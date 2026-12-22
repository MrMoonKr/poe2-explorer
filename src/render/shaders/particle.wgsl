// A particle the graphics card flies itself, as `effects::sim::particles` lays it out, and where the flight leaves it.
struct Particle {
    // xyz where it was born, w its age in seconds.
    start: vec4<f32>,
    // xyz how it was sent, w its emitter.
    launch: vec4<f32>,
    // xy the card's half size, z its roll, w how it faces (0 the camera, 1 along its motion, 2 the ground).
    card: vec4<f32>,
    colour: vec4<f32>,
    // x the share of alpha its life leaves, y its seed, z its atlas cell, w its run, by which it is sorted.
    extra: vec4<f32>,
    // x the share of its life gone.
    life: vec4<f32>,
}

struct Flight {
    // xyz where it is now, w how far from the camera.
    centre: vec4<f32>,
    velocity: vec4<f32>,
}
