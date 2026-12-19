// Surface lighting after the game's `lighting_models` and `environment_mapping` (shaders/renderer/lighting.ffx):
// Lambert diffuse and GGX specular with Smith geometry and the game's Fresnel fit, gloss for roughness.
// As in the game, lights carry no 1/pi, so a white surface under a light of 1 shows white.

// The game's fit of Schlick's Fresnel: exp2((-5.55473 v - 6.98316) v).
fn fresnel(v_dot_h: f32) -> f32 {
    return exp2((-5.55473 * v_dot_h - 6.98316) * v_dot_h);
}

fn gloss_to_roughness(gloss: f32) -> f32 {
    return clamp(1.0 - gloss, 0.0, 1.0);
}

// GGXSpecular: `to_light` and `normal` unit vectors, `view_dir` from the eye toward the surface.
// Includes the cosine of the light's angle, so it is multiplied by the light's intensity alone.
fn ggx_specular(to_light: vec3<f32>, normal: vec3<f32>, view_dir: vec3<f32>, gloss: f32, specular: vec3<f32>) -> vec3<f32> {
    let roughness = gloss_to_roughness(gloss);
    let alpha = max(roughness * roughness, 2e-3);
    let alpha2 = alpha * alpha;
    let to_eye = -view_dir;
    let h = normalize(to_eye + to_light);
    let n_dot_h = clamp(dot(normal, h), 0.0, 1.0);
    let l_dot_n = clamp(dot(to_light, normal), 0.0, 1.0);
    let v_dot_n = clamp(dot(to_eye, normal), 0.0, 1.0);
    let v_dot_h = clamp(dot(to_eye, h), 0.0, 1.0);
    let spread = (alpha2 - 1.0) * n_dot_h * n_dot_h + 1.0;
    let d = alpha2 / (spread * spread);
    let k = alpha * 0.5;
    let g = 1.0 / ((v_dot_n * (1.0 - k) + k) * (l_dot_n * (1.0 - k) + k));
    let f = mix(vec3<f32>(fresnel(v_dot_h)), vec3<f32>(1.0), specular);
    return d * f * g * l_dot_n / 4.0;
}

// What the game reads from its `environment_ggx_sampler` table for a direction and gloss, bias plus scale times the
// specular colour, here from the usual analytic fit of that table (Karis, "Physically Based Shading on Mobile").
fn environment_brdf(n_dot_v: f32, gloss: f32, specular: vec3<f32>) -> vec3<f32> {
    let roughness = gloss_to_roughness(gloss);
    let r = roughness * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a004 = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return specular * ab.x + ab.y;
}

// One light's diffuse light and specular colour on a surface, as ComputeLight adds them.
struct Lit {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
}

fn light_surface(to_light: vec3<f32>, intensity: vec3<f32>, normal: vec3<f32>, view_dir: vec3<f32>, gloss: f32, specular: vec3<f32>) -> Lit {
    var out: Lit;
    out.diffuse = clamp(dot(to_light, normal), 0.0, 1.0) * intensity;
    out.specular = ggx_specular(to_light, normal, view_dir, gloss, specular) * intensity;
    return out;
}
