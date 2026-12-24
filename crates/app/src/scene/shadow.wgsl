// Pohled ze slunce, zapisuje se jen hloubka.

@group(0) @binding(0) var<uniform> light: mat4x4f;

@vertex
fn land(@location(0) position: vec3f) -> @builtin(position) vec4f {
    return light * vec4f(position, 1.0);
}

@vertex
fn tree(@location(0) position: vec3f, @location(4) place: vec3f, @location(5) height: f32, @location(6) turn: f32) -> @builtin(position) vec4f {
    let c = cos(turn);
    let s = sin(turn);
    let p = vec3f(position.x * c + position.z * s, position.y, position.z * c - position.x * s);
    return light * vec4f(place + p * height, 1.0);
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
