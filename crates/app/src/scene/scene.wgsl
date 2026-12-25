// Všechno se počítá v lineárním světle a převádí na barvy obrazovky až na konci každého shaderu.
// Hloubka je obrácená: 1 je u kamery, 0 v nekonečnu.

struct Car {
    position: vec4f, // w: průhlednost
    forward: vec4f,  // w: brzda
};

struct Globals {
    view_projection: mat4x4f,
    from_screen: mat4x4f,
    light: array<mat4x4f, 2>,
    eye: vec4f,      // w: čas pro pohyb šipek
    size: vec4f,     // šířka a výška obrázku, síla barev ztráty, délka trati v metrech
    ribbon: vec4f,   // místa obou aut na trati, počet bodů trati, viditelnost stop
    cars: array<Car, 2>,
    mine: vec4f,
    reference: vec4f,
    loss: vec4f,
    gain: vec4f,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var shadow_map: texture_depth_2d_array;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(3) var digits: texture_2d<f32>;
@group(0) @binding(4) var smooth_sampler: sampler;
@group(0) @binding(5) var foliage: texture_2d_array<f32>;
@group(0) @binding(6) var foliage_sampler: sampler;

const SUN = vec3f(0.5145, 0.6002, 0.6124);
const SUN_COLOR = vec3f(3.3, 3.0, 2.55);

// ---------- společné ----------

fn hash(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2f(1.0, 0.0)), u.x), mix(hash(i + vec2f(0.0, 1.0)), hash(i + vec2f(1.0, 1.0)), u.x), u.y);
}

fn fractal(p: vec2f) -> f32 {
    return noise(p) * 0.53 + noise(p * 2.03 + 7.1) * 0.27 + noise(p * 4.1 - 3.7) * 0.13 + noise(p * 8.3 + 1.9) * 0.07;
}

fn sky_color(direction: vec3f, clouds: bool) -> vec3f {
    let up = max(direction.y, 0.0);
    var color = mix(vec3f(0.62, 0.74, 0.88), vec3f(0.12, 0.27, 0.58), pow(up, 0.55));
    let sun = max(dot(direction, SUN), 0.0);
    color += vec3f(1.0, 0.8, 0.55) * (pow(sun, 8.0) * 0.18 + pow(sun, 400.0) * 3.0);
    // Pod obzorem je za koncem krajiny ještě opar nad loukami.
    color = mix(color, vec3f(0.21, 0.29, 0.14), smoothstep(0.0, 0.30, -direction.y));
    if (clouds && direction.y > 0.015) {
        let p = direction.xz / (direction.y + 0.12) * 1.5;
        let cover = smoothstep(0.50, 0.78, fractal(p + 3.0));
        let shade = smoothstep(0.45, 0.9, fractal(p + 3.0 + SUN.xz * 0.22));
        let cloud = mix(vec3f(1.25, 1.2, 1.12), vec3f(0.62, 0.68, 0.76), shade);
        color = mix(color, cloud, cover * 0.85 * smoothstep(0.015, 0.16, direction.y));
    }
    return color;
}

fn fog(color: vec3f, world: vec3f) -> vec3f {
    let way = world - g.eye.xyz;
    let distance = length(way);
    let amount = 1.0 - exp(-pow(distance / 2600.0, 1.25));
    // Z výšky je vzduch řidší, jinak by při pohledu na celou trať nebylo nic vidět.
    let thin = 1.0 / (1.0 + max(g.eye.y - world.y - 60.0, 0.0) * 0.006);
    let level = normalize(vec3f(way.x, max(way.y, 0.0) + distance * 0.02, way.z));
    return mix(color, sky_color(level, false), clamp(amount * thin, 0.0, 1.0));
}

fn to_screen(color: vec3f) -> vec3f {
    let x = color * 0.82;
    let mapped = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    return pow(clamp(mapped, vec3f(0.0), vec3f(1.0)), vec3f(1.0 / 2.2));
}

fn shadow_layer(world: vec3f, layer: i32) -> vec4f {
    let p = g.light[layer] * vec4f(world, 1.0);
    return vec4f(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5, p.z, max(abs(p.x), abs(p.y)));
}

fn sample_shadow(at: vec3f, layer: i32, spread: f32) -> f32 {
    var lit = 0.0;
    let texel = spread / 2048.0;
    for (var i = -1; i <= 1; i++) {
        for (var j = -1; j <= 1; j++) {
            lit += textureSampleCompareLevel(shadow_map, shadow_sampler, at.xy + vec2f(f32(i), f32(j)) * texel, layer, at.z);
        }
    }
    return lit / 9.0;
}

fn sunlight(world: vec3f, normal: vec3f) -> f32 {
    let near = shadow_layer(world + normal * 0.03, 0);
    if (near.w < 0.96) {
        return sample_shadow(near.xyz + vec3f(0.0, 0.0, -0.0006), 0, 1.1);
    }
    let far = shadow_layer(world + normal * 0.25, 1);
    if (far.w < 0.98) {
        return mix(sample_shadow(far.xyz + vec3f(0.0, 0.0, -0.0012), 1, 1.0), 1.0, smoothstep(0.85, 0.98, far.w));
    }
    return 1.0;
}

// Světlo z oblohy a odražené od země.
fn ambient(normal: vec3f) -> vec3f {
    return mix(vec3f(0.17, 0.18, 0.13), vec3f(0.46, 0.56, 0.74), normal.y * 0.5 + 0.5);
}

// Měkký stín přímo pod autem.
fn under_cars(world: vec3f) -> f32 {
    var light = 1.0;
    for (var i = 0; i < 2; i++) {
        let car = g.cars[i];
        let way = world - car.position.xyz;
        let forward = normalize(car.forward.xz);
        let p = vec2f(dot(way.xz, forward), dot(way.xz, vec2f(forward.y, -forward.x)));
        let d = abs(p) - vec2f(1.95, 0.72);
        let outside = length(max(d, vec2f(0.0))) + min(max(d.x, d.y), 0.0);
        light *= 1.0 - 0.82 * car.position.w * (1.0 - smoothstep(-0.25, 0.55, outside)) * step(abs(way.y), 2.0);
    }
    return light;
}

// ---------- obloha ----------

struct SkyOut {
    @builtin(position) position: vec4f,
    @location(0) at: vec2f,
};

@vertex
fn sky_vertex(@builtin(vertex_index) i: u32) -> SkyOut {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return SkyOut(vec4f(p, 0.0, 1.0), p);
}

@fragment
fn sky_fragment(in: SkyOut) -> @location(0) vec4f {
    let far = g.from_screen * vec4f(in.at, 0.001, 1.0);
    let direction = normalize(far.xyz / far.w - g.eye.xyz);
    return vec4f(to_screen(sky_color(direction, true)), 1.0);
}

// ---------- krajina, silnice a předměty ----------

struct LandIn {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) road: vec4f,
    @location(3) surface: f32,
    @location(4) beside: vec2f, // šířka únikové zóny vlevo a vpravo
};

struct LandOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) road: vec4f,
    @location(3) surface: f32,
    @location(4) beside: vec2f,
};

@vertex
fn land_vertex(in: LandIn) -> LandOut {
    return LandOut(g.view_projection * vec4f(in.position, 1.0), in.position, in.normal, in.road, in.surface, in.beside);
}

fn line_mask(x: f32, center: f32, half: f32, soft: f32) -> f32 {
    return 1.0 - smoothstep(half - soft, half + soft, abs(x - center));
}

fn grass(world: vec3f, distance: f32) -> vec3f {
    let broad = fractal(world.xz * 0.012);
    let patches = noise(world.xz * 0.11);
    let detail = 1.0 - smoothstep(10.0, 90.0, distance);
    let blades = mix(0.5, noise(world.xz * 5.0) * 0.6 + noise(world.xz * vec2f(17.0, 13.0)) * 0.4, detail);
    var color = mix(vec3f(0.040, 0.082, 0.021), vec3f(0.080, 0.112, 0.033), broad);
    color = mix(color, vec3f(0.112, 0.118, 0.050), smoothstep(0.55, 0.95, patches) * 0.45);
    return color * (0.72 + 0.56 * blades);
}

@fragment
fn land_fragment(in: LandOut) -> @location(0) vec4f {
    let distance = length(in.world - g.eye.xyz);
    var normal = normalize(in.normal);
    let across = in.road.x;
    let along = in.road.y;
    let pixel = max(fwidth(across), 0.004);
    let pixel_along = max(fwidth(along), 0.004);
    let fine = 1.0 - smoothstep(6.0, 45.0, distance);
    var color: vec3f;
    var gloss = 0.0;
    var cover = 1.0;

    if (in.surface < 0.5) {
        color = grass(in.world, distance);
        // Pod stromy a dál od trati je země tmavší.
    } else if (in.surface < 2.5) {
        let grain = mix(0.5, hash(floor(in.world.xz * 45.0)), fine * 0.55);
        let wear = fractal(in.world.xz * 0.07);
        let asphalt = vec3f(0.098, 0.101, 0.108) * (0.78 + 0.30 * wear + 0.22 * (grain - 0.5));
        color = asphalt;
        let side = abs(across);
        // Najetá guma v ideální stopě.
        let rubber = exp(-pow((across - in.road.z) / 1.7, 2.0));
        color *= 1.0 - 0.36 * rubber;
        // Černé šmouhy po brzdění a smyku.
        let lane = (across - in.road.z) / 0.27;
        let mark = smoothstep(0.66, 0.86, noise(vec2f(along * 0.022, floor(lane) * 7.3))) * (1.0 - smoothstep(0.30, 0.48, abs(fract(lane) - 0.5)));
        color *= 1.0 - 0.42 * mark * exp(-pow((across - in.road.z) / 2.6, 2.0)) * (1.0 - smoothstep(40.0, 160.0, distance));
        // Záplaty jiného stáří.
        let patch_at = vec2f(floor(along / 23.0), floor((across + 6.5) / 6.5));
        color *= 0.95 + 0.12 * hash(patch_at + 3.1);
        // Podélný spoj asfaltu.
        color *= 1.0 - 0.22 * line_mask(across, 0.3, 0.03, pixel) * fine;
        gloss = 0.35 + 0.3 * rubber;

        let kerb_zone = smoothstep(6.5 - pixel, 6.5 + pixel, side);
        let run_off = smoothstep(7.8 - pixel, 7.8 + pixel, side);
        // Bílá čára na kraji asfaltu.
        let white = line_mask(side, 6.33, 0.09, pixel);
        color = mix(color, vec3f(0.62, 0.62, 0.60) * (0.8 + 0.2 * wear), white * 0.92);
        // Obrubník: červená a bílá po metru a půl.
        let stripes = abs(fract(along / 3.0) - 0.5) * 2.0;
        let stripe = smoothstep(0.5 - pixel_along * 0.7, 0.5 + pixel_along * 0.7, stripes);
        let blur = smoothstep(0.7, 2.2, pixel_along);
        let kerb = mix(vec3f(0.42, 0.035, 0.03), vec3f(0.66, 0.65, 0.62), mix(stripe, 0.5, blur)) * (0.82 + 0.25 * wear);
        let field = grass(in.world, distance);
        let paved = vec3f(0.150, 0.152, 0.156) * (0.80 + 0.35 * wear + 0.15 * (grain - 0.5));
        // Vedle únikové zóny je hned za čárou asfalt, jinak tráva.
        let beside = select(in.beside.y, in.beside.x, across > 0.0);
        let border = mix(field, paved, step(1.0, beside));
        color = mix(color, mix(border, kerb, smoothstep(0.35, 0.65, in.road.w)), kerb_zone);
        gloss *= 1.0 - kerb_zone;
        let paving = smoothstep(1.45, 1.55, in.surface);
        color = mix(color, mix(field, paved, paving), run_off);
        // Startovní čára.
        let start = min(along, g.size.w - along);
        if (start < 1.2 && side < 6.2) {
            let squares = (floor(across / 0.6) + floor((along + 60.0) / 0.6)) % 2.0;
            color = mix(vec3f(0.03), vec3f(0.7), abs(squares)) * (0.8 + 0.2 * wear);
        }
    } else if (in.surface < 3.5) {
        // Svodidla: pozinkovaný plech, po čtyřech metrech přeložený.
        let up = in.road.x;
        let joint = 1.0 - 0.35 * line_mask(fract(along / 4.0) * 4.0, 2.0, 0.02, max(pixel_along, 0.01)) * fine;
        color = vec3f(0.37, 0.39, 0.41) * (0.70 + 0.40 * noise(vec2f(along * 0.6, up * 3.0))) * joint;
        color *= 0.80 + 0.20 * noise(vec2f(along * 2.7, up * 0.8));
        gloss = 0.6;
    } else if (in.surface < 4.5) {
        color = vec3f(0.20, 0.21, 0.22);
    } else if (in.surface < 5.5) {
        // Pruhy na ceduli vzdálenosti.
        color = vec3f(0.80);
        if (abs(in.road.x) < 0.55) {
            let up = in.road.y - 0.80;
            let bar = up / 0.44 + in.road.x * 0.5;
            let stripe = step(0.28, fract(bar)) * step(fract(bar), 0.72) * step(floor(bar), in.road.z - 0.5) * step(0.0, bar);
            color = mix(color, vec3f(0.55, 0.03, 0.03), stripe);
        }
    } else if (in.surface > 6.5 && in.surface < 7.5) {
        // Pneumatiky naskládané na sebe, po pěti sloupcích červené a bílé.
        let tyre = fract((across + 0.2) / 0.23);
        let bulge = sin(tyre * 3.14159);
        let paint = select(vec3f(0.60, 0.59, 0.56), vec3f(0.42, 0.030, 0.025), round(along) % 2.0 > 0.5);
        color = mix(vec3f(0.012), paint * (0.70 + 0.35 * noise(in.world.xz * 6.0 + across * 4.0)), smoothstep(0.10, 0.42, bulge));
        normal = normalize(normal + vec3f(0.0, (tyre - 0.5) * 1.1, 0.0) * step(across, 1.1));
    } else if (in.surface > 7.5 && in.surface < 8.5) {
        // Pletivo. V dálce, kde oka splývají, je jen lehký závoj.
        let q = vec2f(along + across, along - across) / 0.13;
        let soft = max(length(fwidth(q)) * 0.7, 0.02);
        let wire = max(abs(fract(q.x) - 0.5), abs(fract(q.y) - 0.5));
        cover = mix(smoothstep(0.44 - soft, 0.44 + soft, wire), 0.20, smoothstep(0.25, 0.7, soft));
        cover = max(cover, line_mask(across, 3.46, 0.03, pixel));
        // Plot mezi kamerou a mým autem by zakrýval výhled.
        cover *= smoothstep(-2.0, 10.0, distance - length(g.cars[0].position.xyz - g.eye.xyz));
        color = vec3f(0.16, 0.17, 0.18);
    } else if (in.surface > 8.5 && in.surface < 9.5) {
        // Diváci: hlava, ramena a oblečení podle místa.
        let seat = floor(across / 0.52);
        let who = hash(vec2f(seat, round(in.road.z) * 3.7));
        let at = vec2f((fract(across / 0.52) - 0.5) * 0.52 + (who - 0.5) * 0.10, along - 0.06 * fract(who * 17.0));
        let head = length((at - vec2f(0.0, 0.70)) * vec2f(1.15, 1.0)) - 0.098;
        let body = corner_distance(at - vec2f(0.0, 0.26), vec2f(0.19 - 0.05 * smoothstep(0.35, 0.55, at.y), 0.30), 0.12);
        cover = select(0.0, 1.0, min(head, body) < 0.0 && who < 0.80);
        let shade = fract(who * 53.0);
        var cloth = mix(vec3f(0.05, 0.06, 0.09), vec3f(0.55, 0.55, 0.53), shade);
        cloth = select(cloth, vec3f(0.40, 0.03, 0.03), shade > 0.35 && shade < 0.48);
        cloth = select(cloth, vec3f(0.04, 0.14, 0.42), shade > 0.60 && shade < 0.76);
        let face = mix(vec3f(0.20, 0.10, 0.06), vec3f(0.50, 0.31, 0.22), fract(who * 91.0));
        let hair = at.y > 0.735 + 0.03 * (shade - 0.5);
        color = select(cloth * (0.75 + 0.5 * at.y), select(face, face * 0.16, hair), head < 0.0);
        // Z dálky jen barevná směs, jinak by se obraz třpytil.
        let blur = smoothstep(0.10, 0.30, pixel);
        cover = mix(cover, 0.62, blur);
        color = mix(color, vec3f(0.17, 0.15, 0.16) * (0.6 + 0.8 * who), blur);
    } else if (in.surface > 9.5 && in.surface < 10.5) {
        color = vec3f(0.30, 0.305, 0.31) * (0.80 + 0.30 * noise(in.world.xz * 0.9 + in.world.y));
    } else if (in.surface > 10.5) {
        // Pruh na střeše tribuny.
        let slant = fract((across + along) / 6.0);
        color = select(vec3f(0.55, 0.55, 0.54), vec3f(0.030, 0.105, 0.33), slant < 0.62);
        color = select(color, vec3f(0.42, 0.03, 0.03), slant > 0.66 && slant < 0.76);
    } else {
        // Startovní brána: tmavý panel se šachovnicí na krajích.
        color = vec3f(0.028, 0.031, 0.036);
        let x = abs(in.road.x);
        if (x < 9.0 && x > 6.6) {
            color = mix(vec3f(0.03), vec3f(0.75), abs((floor(x / 0.375) + floor(in.road.y / 0.375)) % 2.0));
        }
    }

    if (cover < 0.05) {
        discard;
    }
    let way = normalize(g.eye.xyz - in.world);
    if (abs(in.surface - 3.0) < 0.5 && dot(normal, way) < 0.0) {
        normal = -normal;
    }
    let lit = sunlight(in.world, normal) * max(dot(normal, SUN), 0.0);
    let contact = under_cars(in.world);
    var result = color * (SUN_COLOR * lit * mix(contact, 1.0, 0.5) + ambient(normal) * contact);
    if (gloss > 0.0) {
        let middle = normalize(way + SUN);
        let shine = pow(max(dot(normal, middle), 0.0), 60.0) * 0.5;
        let grazing = pow(1.0 - max(dot(normal, way), 0.0), 5.0);
        result += (SUN_COLOR * shine * lit * 0.10 + sky_color(reflect(-way, normal), false) * grazing * 0.10) * gloss * contact;
    }
    let haze = select(0.0, clamp(-along, 0.0, 1.0), in.surface < 0.5);
    return vec4f(to_screen(mix(fog(result, in.world), sky_color(-way, false), haze)), cover);
}

// ---------- stromy ----------

struct TreeIn {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) light: f32,
    @location(3) part: f32, // 0 vnitřek koruny, 1 kmen, 2 větev jehličnanu, 3 trs listí
    @location(9) picture: vec2f,
    @location(4) place: vec3f,
    @location(5) height: f32,
    @location(6) turn: f32,
    @location(7) tint: f32,
    @location(8) kind: f32,
};

struct TreeOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) picture: vec2f,
    @location(4) @interpolate(flat) part: f32,
};

fn turned(p: vec3f, angle: f32) -> vec3f {
    let c = cos(angle);
    let s = sin(angle);
    return vec3f(p.x * c + p.z * s, p.y, p.z * c - p.x * s);
}

@vertex
fn tree_vertex(in: TreeIn) -> TreeOut {
    let world = in.place + turned(in.position, in.turn) * in.height;
    let fir = mix(vec3f(0.024, 0.050, 0.024), vec3f(0.046, 0.074, 0.026), in.tint);
    let leaf = mix(vec3f(0.036, 0.074, 0.016), vec3f(0.078, 0.104, 0.022), in.tint);
    let trunk = mix(vec3f(0.070, 0.050, 0.036), vec3f(0.085, 0.078, 0.066), in.kind);
    let color = select(mix(fir, leaf, in.kind), trunk, abs(in.part - 1.0) < 0.5) * in.light;
    return TreeOut(g.view_projection * vec4f(world, 1.0), world, turned(in.normal, in.turn), color, in.picture, in.part);
}

@fragment
fn tree_fragment(in: TreeOut) -> @location(0) vec4f {
    let sampled = textureSample(foliage, foliage_sampler, in.picture, i32(in.part > 2.5)).rg;
    let drawn = in.part > 1.5;
    // Okraj listu je ostrý na šířku jednoho bodu.
    let cover = select(1.0, clamp((sampled.r - 0.5) / max(fwidth(sampled.r), 0.02) + 0.5, 0.0, 1.0), drawn);
    if (cover < 0.05) {
        discard;
    }
    let normal = normalize(in.normal);
    let way = normalize(g.eye.xyz - in.world);
    let bark = 0.65 + 0.7 * noise(vec2f(atan2(in.normal.z, in.normal.x) * 9.0, in.world.y * 1.7));
    let rough = 0.70 + 0.6 * noise(in.world.xz * 2.3 + in.world.y * 1.9);
    let tone = select(select(rough, bark, in.part > 0.5), 0.30 + 1.45 * sampled.g, drawn);
    let shade = sunlight(in.world + normal * 0.35, normal);
    let sun = max(dot(normal, SUN) * 0.75 + 0.25, 0.0) * shade;
    // Slunce prosvítá listím, když se na něj díváme proti světlu.
    let through = pow(max(dot(-way, SUN), 0.0), 3.0) * 0.8 * mix(0.3, 1.0, shade) * f32(drawn);
    let color = in.color * tone * (SUN_COLOR * (sun + through * vec3f(1.0, 1.05, 0.5)) + ambient(normal) * 0.9);
    return vec4f(to_screen(fog(color, in.world)), cover);
}

// ---------- auto ----------

struct CarIn {
    @location(0) position: vec4f, // i16 -1..1, w: kolik oblohy je odsud vidět
    @location(1) normal: vec4f,
    @location(2) row0: vec4f,
    @location(3) row1: vec4f,
    @location(4) row2: vec4f,
    @location(5) color: vec4f,    // w: průhlednost
    @location(6) extra: vec4f,    // brzda, číslo kola, 1 u kol auta, natočení kola
};

struct CarOut {
    @invariant @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) local: vec3f,
    @location(3) @interpolate(flat) material: u32,
    @location(4) @interpolate(flat) color: vec4f,
    @location(5) @interpolate(flat) extra: vec4f,
    @location(6) shade: f32,
};

@vertex
fn car_vertex(in: CarIn, @location(7) material: u32) -> CarOut {
    let local = in.position.xyz * (32767.0 / 8000.0);
    let world = vec3f(dot(in.row0, vec4f(local, 1.0)), dot(in.row1, vec4f(local, 1.0)), dot(in.row2, vec4f(local, 1.0)));
    let normal = vec3f(dot(in.row0.xyz, in.normal.xyz), dot(in.row1.xyz, in.normal.xyz), dot(in.row2.xyz, in.normal.xyz));
    return CarOut(g.view_projection * vec4f(world, 1.0), world, normal, local, material >> 16u, in.color, in.extra, in.position.w);
}

fn corner_distance(p: vec2f, half: vec2f, round: f32) -> f32 {
    let d = abs(p) - half + round;
    return length(max(d, vec2f(0.0))) + min(max(d.x, d.y), 0.0) - round;
}

fn digit_mask(at: vec2f, digit: u32) -> f32 {
    // `at` je od 0 do 1 v poli číslice, y dolů.
    if (any(at < vec2f(0.0)) || any(at > vec2f(1.0))) {
        return 0.0;
    }
    let y = clamp(at.y, 0.01, 0.99);
    let d = textureSampleLevel(digits, smooth_sampler, vec2f(at.x, (y + f32(digit)) / 10.0), 0.0).r;
    return smoothstep(0.44, 0.56, d);
}

fn number_mask(p: vec2f, height: f32, number: u32) -> f32 {
    let wide = height * 0.62;
    if (number > 99u) {
        let a = digit_mask(vec2f(p.x / wide + 1.5, 0.5 - p.y / height), (number / 100u) % 10u);
        let b = digit_mask(vec2f(p.x / wide + 0.5, 0.5 - p.y / height), (number / 10u) % 10u);
        let c = digit_mask(vec2f(p.x / wide - 0.5, 0.5 - p.y / height), number % 10u);
        return max(a, max(b, c));
    }
    if (number > 9u) {
        let a = digit_mask(vec2f(p.x / wide + 1.0, 0.5 - p.y / height), number / 10u);
        let b = digit_mask(vec2f(p.x / wide, 0.5 - p.y / height), number % 10u);
        return max(a, b);
    }
    return digit_mask(vec2f(p.x / wide + 0.5, 0.5 - p.y / height), number);
}

fn seam(d: f32, pixel: f32) -> f32 {
    return 1.0 - smoothstep(0.0025, 0.0025 + pixel * 1.2, abs(d));
}

fn below(edge: f32, x: f32, pixel: f32) -> f32 {
    return 1.0 - smoothstep(-pixel, pixel, x - edge);
}

// Závodní polep: tmavý střed, šikmé klíny na boku, startovní číslo a spáry dílů.
fn paint(in: CarOut) -> vec3f {
    let p = in.local;
    let side = abs(p.y);
    let pixel = max(length(fwidth(p)) * 0.6, 0.0008);
    let base = in.color.rgb;
    let deep = base * 0.16 + vec3f(0.004);
    let white = vec3f(0.78);
    var color = base;

    // Střední pás od masky přes střechu až na záď, dozadu se zužuje.
    let up = step(0.60, p.z);
    let half = 0.13 + 0.17 * smoothstep(0.4, 3.0, p.x) - 0.10 * smoothstep(2.9, 3.5, p.x);
    color = mix(color, deep, below(half, side, pixel) * up);
    color = mix(color, white, below(0.011, abs(side - half - 0.030), pixel) * up);

    // Bok: tmavý klín u prahu, nad ním bílá linka a za dveřmi tři šikmé pruhy.
    let flank = smoothstep(0.76, 0.80, side) * step(p.x, 2.62);
    let rise = p.z - (0.395 + 0.100 * (1.9 - p.x) * step(p.x, 1.9));
    color = mix(color, vec3f(0.010, 0.011, 0.014), below(0.0, rise, pixel) * flank);
    color = mix(color, white, below(0.009, abs(rise - 0.024), pixel) * flank);
    let slant = p.x - 0.75 * (p.z - 0.70);
    for (var i = 0; i < 3; i++) {
        let at = 0.36 - f32(i) * 0.135;
        let bar = below(0.046 - 0.011 * f32(i), abs(slant - at), pixel) * step(0.04, rise) * step(p.z, 0.90) * flank;
        color = mix(color, select(deep, white, i == 0), bar);
    }

    // Spáry dveří, kapoty, zadního víka a nárazníků.
    let door = max(max(max(p.x - 1.72 + 0.10 * (p.z - 0.5), 0.52 - 0.22 * (p.z - 0.5) - p.x), 0.22 - p.z), p.z - 0.925);
    let lid = max(side - 0.66 + 0.10 * smoothstep(2.4, 3.4, p.x), max(p.x - 3.24 + 0.22 * side * side, 1.70 - 0.18 * side * side - p.x));
    let boot = max(side - 0.60, max(p.x + 0.72, -0.93 - p.x));
    let bumper = p.x - 3.06 + 0.35 * (p.z - 0.55);
    let rear_bumper = p.x + 0.50 + 0.25 * (p.z - 0.5);
    var gap = seam(door, pixel) * step(0.7, side);
    gap = max(gap, seam(lid, pixel) * step(0.6, p.z) * step(1.5, p.x));
    gap = max(gap, seam(boot, pixel) * step(0.8, p.z));
    gap = max(gap, seam(bumper, pixel) * step(0.72, side) * step(p.z, 0.72));
    gap = max(gap, seam(rear_bumper, pixel) * step(0.72, side) * step(p.z, 0.70));
    // Víčko nádrže a rychloupínáky kapoty.
    let cap = length(vec2f(p.x + 0.12, p.z - 0.835));
    gap = max(gap, seam(cap - 0.058, pixel) * step(0.7, side));
    let pin = min(length(vec2f(p.x - 3.02, side - 0.47)), length(vec2f(p.x - 1.86, side - 0.55)));
    color = mix(color, vec3f(0.30), below(0.021, pin, pixel) * up);
    gap = max(gap, max(seam(pin - 0.021, pixel), below(0.006, pin, pixel)) * up);
    color = mix(color, vec3f(0.003), gap * 0.92);

    // Číslo je číslo kola. Na každém boku se čte zleva doprava.
    if (side > 0.78 && p.z < 0.9) {
        let at = vec2f((1.13 - p.x) * sign(p.y), p.z - 0.672);
        let plate = corner_distance(at + vec2f(at.y * 0.18, 0.0), vec2f(0.245, 0.165), 0.02);
        color = mix(color, vec3f(0.80), below(0.0, plate, pixel));
        color = mix(color, base * 0.8, below(0.006, abs(plate + 0.016), pixel));
        color = mix(color, vec3f(0.008), number_mask(at, 0.26, u32(in.extra.y + 0.5)));
    }
    return color;
}

struct Look {
    color: vec3f,
    rough: f32,
    mirror: f32, // odraz při kolmém pohledu
    metal: f32,
    glow: vec3f,
};

// Okolí odražené v laku: obloha, pás lesa a silnice.
fn surroundings(direction: vec3f, rough: f32) -> vec3f {
    let soft = 0.02 + rough * 0.5;
    let ground = vec3f(0.10, 0.105, 0.10);
    let forest = vec3f(0.030, 0.048, 0.028);
    let turn = atan2(direction.z, direction.x);
    let ridge = 0.13 + (0.05 * sin(turn * 9.0) + 0.05 * noise(vec2f(turn * 38.0, 3.0))) * (1.0 - rough);
    var color = mix(forest, sky_color(normalize(vec3f(direction.x, max(direction.y, 0.02), direction.z)), rough < 0.15), smoothstep(ridge - soft, ridge + soft, direction.y));
    color = mix(ground, color, smoothstep(-0.03 - soft, 0.0 + soft, direction.y));
    return color;
}

fn car_look(in: CarOut) -> Look {
    let p = in.local;
    let brake = in.extra.x;
    switch in.material {
        case 0u: { return Look(paint(in), 0.10, 0.05, 0.0, vec3f(0.0)); }
        case 1u: {
            // Karbon, vazba je vidět jen zblízka.
            let near = 1.0 - smoothstep(2.0, 8.0, length(in.world - g.eye.xyz));
            let weave = step(0.5, fract((floor(p.x * 90.0) + floor((p.y + p.z) * 90.0)) * 0.5));
            return Look(vec3f(0.020, 0.021, 0.024) * (1.0 + near * 0.8 * (weave - 0.5)), 0.28, 0.045, 0.0, vec3f(0.0));
        }
        case 3u, 10u: { return Look(vec3f(0.006), select(0.9, 0.12, in.material == 10u), 0.03, 0.0, vec3f(0.0)); }
        case 4u: {
            // Čočka je uprostřed přepálená, ke kraji slábne.
            let y = abs(p.y);
            let d = min(length(vec2f(y - 0.695, p.z - 0.648)), length(vec2f(y - 0.800, p.z - 0.672))) / 0.030;
            let core = select(2.6, mix(2.8, 0.35, smoothstep(0.25, 1.0, d)), d < 1.1);
            return Look(vec3f(0.3), 0.10, 0.06, 0.0, vec3f(0.93, 0.98, 1.10) * core);
        }
        case 5u: {
            // Koncové světlo: dvě svítící linky v tmavě červeném skle. Při brzdění svítí naplno celé.
            let side = abs(p.y);
            let middle = 0.766 - 0.018 * smoothstep(0.55, 0.99, side);
            let line = 1.0 - smoothstep(0.0035, 0.0075, abs(abs(p.z - middle) - 0.013));
            let cells = 0.75 + 0.25 * step(0.16, fract(side * 42.0));
            let light = 0.03 + line * 0.75 + brake * (1.1 + line * 4.5) * cells;
            return Look(vec3f(0.045, 0.003, 0.003), 0.06, 0.06, 0.0, vec3f(1.0, 0.028, 0.014) * light);
        }
        case 6u: {
            let r = length(p.xz);
            let side_text = smoothstep(0.268, 0.272, r) * (1.0 - smoothstep(0.292, 0.296, r)) * step(0.10, abs(p.y));
            let angle = atan2(p.z, p.x);
            let dash = step(0.35, abs(fract(angle / 3.14159) - 0.5)) * step(0.3, fract(angle * 6.0));
            return Look(mix(vec3f(0.012), vec3f(0.45), side_text * dash), 0.75, 0.03, 0.0, vec3f(0.0));
        }
        case 7u: {
            // Ráfek je tmavý, lem kolem dokola leštěný.
            let r = length(p.xz);
            let lip = smoothstep(0.224, 0.228, r) * in.extra.z;
            return Look(mix(vec3f(0.075, 0.078, 0.084), vec3f(0.62), lip), mix(0.30, 0.16, lip), 0.0, 0.9, vec3f(0.0));
        }
        case 8u: { return Look(vec3f(0.18, 0.17, 0.16), 0.40, 0.0, 0.7, vec3f(1.0, 0.16, 0.02) * brake * brake * 0.35); }
        case 11u: { return Look(vec3f(0.022, 0.023, 0.026), 0.75, 0.03, 0.0, vec3f(0.0)); }
        case 12u: {
            // Přilba v barvě auta s bílým pruhem a tmavým hledím.
            let visor = step(0.385, p.x) * step(abs(p.z - 0.985), 0.036);
            let band = step(abs(p.y - 0.35), 0.022);
            return Look(mix(mix(in.color.rgb * 1.5, vec3f(0.8), band), vec3f(0.01), visor), 0.12, 0.05, 0.0, vec3f(0.0));
        }
        case 13u: { return Look(vec3f(0.46, 0.47, 0.49), 0.7, 0.03, 0.0, vec3f(0.0)); }
        case 14u: { return Look(vec3f(0.60, 0.035, 0.02), 0.25, 0.05, 0.0, vec3f(0.0)); }
        case 15u: {
            // Pletivo v zadním otvoru.
            let q = vec2f(p.y + p.z * 0.58, p.y - p.z * 0.58) * 62.0;
            let soft = clamp(length(fwidth(q)), 0.02, 0.5);
            let cell = max(abs(fract(q.x) - 0.5), abs(fract(q.y) - 0.5));
            let wire = mix(smoothstep(0.36, 0.36 + soft, cell), 0.35, smoothstep(0.25, 0.5, soft));
            return Look(vec3f(0.004 + 0.05 * wire), 0.5, 0.02, 0.0, vec3f(0.0));
        }
        default: { return Look(vec3f(0.62, 0.63, 0.65), 0.18, 0.0, 1.0, vec3f(0.0)); }
    }
}

@fragment
fn car_fragment(in: CarOut) -> @location(0) vec4f {
    let look = car_look(in);
    let way = normalize(g.eye.xyz - in.world);
    var normal = normalize(in.normal);
    let facing = max(dot(normal, way), 0.001);
    let sun_facing = max(dot(normal, SUN), 0.0);
    let shadow = sunlight(in.world, normal);
    let lit = sun_facing * shadow;

    // Kola nevědí o podběhu nad sebou, proto dostanou míň světla rovnou.
    let open = in.shade * in.shade * select(1.0, 0.7, in.extra.z > 0.5);

    let base_mirror = mix(vec3f(look.mirror), look.color, look.metal);
    let fresnel = base_mirror + (max(vec3f(1.0 - look.rough), base_mirror) - base_mirror) * pow(1.0 - facing, 5.0);
    let middle = normalize(way + SUN);
    let a = max(look.rough * look.rough, 0.004);
    let nh = max(dot(normal, middle), 0.0);
    let spread = nh * nh * (a * a - 1.0) + 1.0;
    let highlight = min(a * a / (3.14159 * spread * spread), 60.0) * 0.25;

    let matte = look.color * (1.0 - look.metal) * (SUN_COLOR * lit + ambient(normal) * open);
    let mirrored = surroundings(reflect(-way, normal), look.rough) * fresnel * mix(open, 1.0, 0.15);
    let color = matte + mirrored + SUN_COLOR * highlight * fresnel * lit + look.glow;
    return vec4f(to_screen(fog(color, in.world)), in.color.a);
}

// Skla: tmavší pohled dovnitř a přes něj odraz okolí.
@fragment
fn glass_fragment(in: CarOut) -> @location(0) vec4f {
    let p = in.local;
    let way = normalize(g.eye.xyz - in.world);
    let normal = normalize(in.normal);
    let facing = max(dot(normal, way), 0.0);
    let fresnel = 0.05 + 0.95 * pow(1.0 - facing, 5.0);
    let lit = max(dot(normal, SUN), 0.0) * sunlight(in.world, normal);
    let glint = pow(max(dot(normal, normalize(way + SUN)), 0.0), 900.0) * 12.0;
    let lamp = p.x > 2.5;
    var color = surroundings(reflect(-way, normal), 0.02) * fresnel + SUN_COLOR * glint * lit;
    var cover = select(0.42, 0.06, lamp) + 0.4 * fresnel;
    // Pruh přes horní okraj čelního skla.
    let banner = smoothstep(1.128, 1.131, p.z) * step(0.80, p.x);
    if (banner > 0.0) {
        color = mix(color, in.color.rgb * 0.12 * (SUN_COLOR * lit + ambient(normal)) + color, banner);
        cover = mix(cover, 1.0, banner);
    }
    return vec4f(to_screen(fog(color, in.world)), cover) * in.color.a;
}

// Jen hloubka průhledného auta, ať skrz něj nejsou vidět jeho vlastní vnitřky.
@fragment
fn car_depth_only(in: CarOut) {}

// ---------- záře brzdových světel ----------

struct GlowOut {
    @builtin(position) clip: vec4f,
    @location(0) at: vec2f,
    @location(1) @interpolate(flat) strength: f32,
};

@vertex
fn glow_vertex(@builtin(vertex_index) i: u32, @builtin(instance_index) lamp: u32) -> GlowOut {
    let car = g.cars[lamp / 2u];
    let corner = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    let forward = car.forward.xyz;
    let left = normalize(vec3f(forward.z, 0.0, -forward.x));
    let side = select(-1.0, 1.0, (lamp & 1u) == 0u);
    let place = car.position.xyz - forward * 2.30 + left * side * 0.72 + vec3f(0.0, 0.75, 0.0);
    // Zepředu světla vidět nejsou.
    let visible = smoothstep(0.0, 0.35, dot(normalize(place - g.eye.xyz), forward));
    var clip = g.view_projection * vec4f(place, 1.0);
    let radius = 0.62;
    let scale = length(vec3f(g.view_projection[0].y, g.view_projection[1].y, g.view_projection[2].y));
    clip += vec4f(corner.x * radius * scale * g.size.y / g.size.x, corner.y * radius * scale * 0.7, 0.0, 0.0);
    return GlowOut(clip, corner, car.forward.w * visible * car.position.w);
}

@fragment
fn glow_fragment(in: GlowOut) -> @location(0) vec4f {
    let fall = max(1.0 - length(in.at), 0.0);
    return vec4f(vec3f(1.0, 0.10, 0.05) * fall * fall * in.strength * 0.55, 0.0);
}

// ---------- stopy na silnici ----------

struct RibbonIn {
    @location(0) position: vec3f,
    @location(1) across: f32,  // -1 až 1
    @location(2) station: f32, // číslo bodu trati
    @location(3) value: f32,   // stopa: brzda, ztráta: -1 až 1
    @location(4) kind: f32,
};

struct RibbonOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) across: f32,
    @location(2) station: f32,
    @location(3) value: f32,
    @location(4) @interpolate(flat) kind: f32,
};

@vertex
fn ribbon_vertex(in: RibbonIn) -> RibbonOut {
    var clip = g.view_projection * vec4f(in.position, 1.0);
    // Kousek blíž ke kameře, ať se stopa netluče se silnicí.
    clip.z *= 1.0015;
    return RibbonOut(clip, in.position, in.across, in.station, in.value, in.kind);
}

@fragment
fn ribbon_fragment(in: RibbonOut) -> @location(0) vec4f {
    let edge = 1.0 - smoothstep(1.0 - min(fwidth(in.across) * 1.5, 0.9), 1.0, abs(in.across));
    var color: vec3f;
    var alpha: f32;
    if (in.kind < 1.5) {
        // Stopa auta. Kde se brzdí, je přes celou šířku, jinak tenká.
        color = select(g.reference.rgb, g.mine.rgb, in.kind < 0.5);
        let at = select(g.ribbon.y, g.ribbon.x, in.kind < 0.5);
        let ahead = in.station - at;
        let braking = smoothstep(0.08, 0.2, in.value);
        let thin = 1.0 - smoothstep(0.30, 0.36 + fwidth(in.across), abs(in.across));
        alpha = mix(thin * 0.80, edge * 0.92, braking);
        alpha *= (1.0 - smoothstep(40.0, 85.0, ahead)) * smoothstep(-60.0, -25.0, ahead) * g.ribbon.w;
    } else if (in.kind < 2.5) {
        // Ztráta a zisk, při pohledu na celou trať širší než silnice, ať je vidět.
        if (g.size.z < 0.5) {
            discard;
        }
        color = mix(vec3f(0.90), select(g.gain.rgb, g.loss.rgb, in.value > 0.0), smoothstep(0.08, 0.40, abs(in.value)));
        return vec4f(color, edge);
    } else {
        // Mezera mezi auty: šipky ve směru jízdy.
        let low = min(g.ribbon.x, g.ribbon.y);
        let high = max(g.ribbon.x, g.ribbon.y);
        if (in.station < low || in.station > high) {
            discard;
        }
        let losing = g.ribbon.x < g.ribbon.y;
        color = select(g.gain.rgb, g.loss.rgb, losing);
        let step_length = g.size.w / g.ribbon.z;
        let along = in.station * step_length + abs(in.across) * 1.1;
        let arrow = abs(fract(along / 2.4) - 0.5) * 2.0;
        let soft = clamp(fwidth(along) / 1.2, 0.02, 0.5);
        let shape = mix(smoothstep(0.42 - soft, 0.42 + soft, arrow), 0.55, smoothstep(0.35, 0.5, soft));
        let ends = smoothstep(0.55, 1.1, in.station - low) * smoothstep(0.75, 1.3, high - in.station);
        alpha = (0.16 + 0.80 * shape) * edge * ends * g.ribbon.w;
    }
    let lit = mix(0.70, 1.0, sunlight(in.world, vec3f(0.0, 1.0, 0.0)));
    // Barva stopy má být stejná jako v grafech, proto neprochází převodem světla.
    return vec4f(color * lit, alpha);
}
