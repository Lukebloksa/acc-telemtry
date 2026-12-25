// Pohled ze slunce, zapisuje se jen hloubka.

@group(0) @binding(0) var<uniform> light: mat4x4f;
@group(0) @binding(1) var foliage: texture_2d_array<f32>;
@group(0) @binding(2) var foliage_sampler: sampler;

struct TreeOut {
    @builtin(position) clip: vec4f,
    @location(0) picture: vec2f,
    @location(1) part: f32,
};

@vertex
fn land(@location(0) position: vec3f, @location(3) surface: f32) -> @builtin(position) vec4f {
    // Pletivo skoro žádný stín nemá, proto se celé schová mimo obrázek.
    if (abs(surface - 8.0) < 0.5) {
        return vec4f(0.0, 0.0, -1.0, 1.0);
    }
    return light * vec4f(position, 1.0);
}

@vertex
fn tree(@location(0) position: vec3f, @location(4) place: vec3f, @location(5) height: f32, @location(6) turn: f32, @location(3) part: f32, @location(9) picture: vec2f) -> TreeOut {
    let c = cos(turn);
    let s = sin(turn);
    let p = vec3f(position.x * c + position.z * s, position.y, position.z * c - position.x * s);
    return TreeOut(light * vec4f(place + p * height, 1.0), picture, part);
}

@fragment
fn tree_cut(in: TreeOut) {
    let shape = textureSample(foliage, foliage_sampler, in.picture, i32(in.part > 2.5)).r;
    if (in.part > 1.5 && shape < 0.5) {
        discard;
    }
}

@vertex
fn car(
    @location(0) position: vec4f,
    @location(2) row0: vec4f,
    @location(3) row1: vec4f,
    @location(4) row2: vec4f,
) -> @builtin(position) vec4f {
    let p = vec4f(position.xyz * (32767.0 / 8000.0), 1.0);
    return light * vec4f(dot(row0, p), dot(row1, p), dot(row2, p), 1.0);
}
