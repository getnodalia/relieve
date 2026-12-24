// SPDX-License-Identifier: MIT OR Apache-2.0
// Colours are linear until the very end; what is written is ready for the screen.

const PI = 3.14159265;

struct Lamp {
    at: vec4f,      // w: 0 a sun, 1 a ball, 2 a sheet
    ahead: vec4f,   // w: how large it is, squared
    color: vec4f,
    cone: vec4f,    // cosines of a spot, outside and inside; 2 for none
}

struct Frame {
    to_clip: mat4x4f,
    from_clip: mat4x4f,
    eye: vec4f,      // w: 1 without perspective
    ahead: vec4f,
    right: vec4f,
    up: vec4f,
    size: vec4f,     // pixels, pixels per point, lamps
    horizon: vec4f,  // w: 1 for a sky, 2 for a picture; then x is how strong
    zenith: vec4f,   // w: exposure
    ground: vec4f,   // w: 1 for film; for a picture, the cosine and sine of its turn
    accent: vec4f,
    grid: vec4f,
    clay: vec4f,
    axis_x: vec4f,
    axis_y: vec4f,
    plane_u: vec4f,  // the grid's plane; w: metres of its large squares
    plane_v: vec4f,
    lamps: array<Lamp, 16>,
}

struct Thing {
    place: mat4x4f,
    normal: mat4x4f,
    tint: vec4f,
    low: vec4f,      // its lowest corner, and one over its size
    share: vec4f,
}

struct Skin {
    base: vec4f,       // w: alpha
    emission: vec4f,   // w: 1 for a mask, 2 for a blend
    rough: vec4f,      // roughness, metal, reflectance head on, strength of the normals
    coat: vec4f,       // how much varnish, and its roughness
    sheen: vec4f,      // w: roughness
    has: vec4f,        // which pictures there are
    turn: array<vec4f, 5>, // a 2x2 for each picture
    move_: array<vec4f, 5>,
    // For nodes: what the inside leaves of its colour, and how strong it glows; how much of it
    // covers, the metres of its relief, and whether there is a picture of its shade.
    deep: vec4f,
    more: vec4f,
}

@group(0) @binding(0) var<uniform> f: Frame;
@group(0) @binding(1) var sky_t: texture_2d<f32>;
@group(0) @binding(2) var soft_t: texture_2d_array<f32>;
@group(0) @binding(3) var sky_s: sampler;
@group(1) @binding(0) var<uniform> o: Thing;
@group(2) @binding(0) var<uniform> m: Skin;
@group(2) @binding(1) var base_t: texture_2d<f32>;
@group(2) @binding(2) var base_s: sampler;
@group(2) @binding(3) var rough_t: texture_2d<f32>;
@group(2) @binding(4) var rough_s: sampler;
@group(2) @binding(5) var normal_t: texture_2d<f32>;
@group(2) @binding(6) var normal_s: sampler;
@group(2) @binding(7) var glow_t: texture_2d<f32>;
@group(2) @binding(8) var glow_s: sampler;
@group(2) @binding(9) var shade_t: texture_2d<f32>;
@group(2) @binding(10) var shade_s: sampler;

fn to_screen(c: vec3f) -> vec3f {
    let v = clamp(c, vec3f(0.0), vec3f(1.0));
    return select(1.055 * pow(v, vec3f(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3f(0.0031308));
}

// The same as in the render, so that both agree.
fn tone(light: vec3f) -> vec3f {
    var c = max(light, vec3f(0.0)) * exp2(f.zenith.w);
    if f.ground.w < 0.5 {
        return to_screen(c);
    }
    let start = 0.76;
    let x = min(c.r, min(c.g, c.b));
    c -= select(0.04, x - 6.25 * x * x, x < 0.08);
    let peak = max(c.r, max(c.g, c.b));
    if peak >= start {
        let d = 1.0 - start;
        let kept = 1.0 - d * d / (peak + d - start);
        c = mix(c * (kept / peak), vec3f(kept), 1.0 - 1.0 / (0.15 * (peak - kept) + 1.0));
    }
    return to_screen(c);
}

struct Point {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) object: vec3f,
    @location(4) own: vec3f,
}

@vertex
fn surface(@location(0) at: vec3f, @location(1) normal: vec3f, @location(2) uv: vec2f) -> Point {
    var p: Point;
    let world = o.place * vec4f(at, 1.0);
    p.world = world.xyz;
    p.clip = f.to_clip * world;
    p.normal = (o.normal * vec4f(normal, 0.0)).xyz;
    p.uv = uv;
    p.object = at;
    p.own = normal;
    return p;
}

fn towards_eye(world: vec3f) -> vec3f {
    if f.eye.w > 0.5 {
        return -f.ahead.xyz;
    }
    return normalize(f.eye.xyz - world);
}

// The normal on the side that is seen.
fn seen(p: Point, v: vec3f) -> vec3f {
    let flat_n = cross(dpdx(p.world), dpdy(p.world));
    var n = p.normal;
    if dot(n, n) < 1e-12 {
        n = flat_n;
    }
    n = normalize(n);
    let facing = dot(n, v);
    // At the rim of a round shape a smooth normal can point a little away. Turned round it would
    // be lit from behind, and show as dark specks.
    if facing < 0.0 && facing > -0.25 {
        return normalize(n - v * facing);
    }
    return select(n, -n, facing < 0.0);
}

// Clay under two lamps that go with the eye, to judge a shape by.
@fragment
fn clay(p: Point) -> @location(0) vec4f {
    let v = towards_eye(p.world);
    let n = seen(p, v);
    let l = vec3f(dot(n, f.right.xyz), dot(n, f.up.xyz), -dot(n, f.ahead.xyz));
    let key = max(dot(l, normalize(vec3f(-0.5, 0.75, 0.6))), 0.0);
    let fill = max(dot(l, normalize(vec3f(0.8, 0.1, 0.5))), 0.0);
    let sky = 0.5 + 0.5 * dot(n, vec3f(0.0, 0.0, 1.0));
    let h = normalize(normalize(vec3f(-0.5, 0.75, 0.6)) + vec3f(0.0, 0.0, 1.0));
    let shine = pow(max(dot(l, h), 0.0), 40.0) * 0.07;
    let light = 0.2 + 0.22 * sky + 0.54 * key + 0.16 * fill;
    return vec4f(to_screen(f.clay.rgb * o.tint.rgb * light + shine), 1.0);
}

fn placed(uv: vec2f, i: i32) -> vec2f {
    let t = m.turn[i];
    let p = vec2f(dot(t.xy, uv), dot(t.zw, uv)) + m.move_[i].xy;
    return vec2f(p.x, 1.0 - p.y);
}

// Where a direction is in the picture around the scene.
fn place_around(d: vec3f) -> vec2f {
    let t = f.ground.xy;
    let x = d.x * t.x + d.y * t.y;
    let y = d.y * t.x - d.x * t.y;
    // The angle has none to give straight up.
    let turn = select(atan2(x, y), 0.0, abs(x) + abs(y) < 1e-7);
    return vec2f(0.5 + turn / (2.0 * PI), acos(clamp(d.z, -1.0, 1.0)) / PI);
}

fn sky_light(d: vec3f) -> vec3f {
    return textureSampleLevel(sky_t, sky_s, place_around(d), 0.0).rgb * f.horizon.x;
}

// Layers 0 to 5 are for a roughness from 0.25 to 1, and 6 for light from everywhere.
fn soft_light(d: vec3f, layer: i32) -> vec3f {
    return textureSampleLevel(soft_t, sky_s, place_around(d), layer, 0.0).rgb * f.horizon.x;
}

@fragment
fn sky(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2f(at.x, f.size.y - at.y) / f.size.xy * 2.0 - 1.0;
    let far = f.from_clip * vec4f(p, 1.0, 1.0);
    return vec4f(tone(sky_light(normalize(far.xyz / far.w - f.eye.xyz))), 1.0);
}

// What a surface that shines reflects from `d`; `n` is where it faces.
fn world_mirror(d: vec3f, n: vec3f, rough: f32) -> vec3f {
    if f.horizon.w < 1.5 {
        return mix(world_light(d, 0.05 + rough), world_around(n), max(rough * rough, 0.002));
    }
    if rough < 0.25 {
        return mix(sky_light(d), soft_light(d, 0), rough * 4.0);
    }
    let step = min((rough - 0.25) / 0.15, 5.0);
    let below = i32(step);
    return mix(soft_light(d, below), soft_light(d, min(below + 1, 5)), fract(step));
}

fn world_light(d: vec3f, blur: f32) -> vec3f {
    if f.horizon.w < 0.5 {
        return f.horizon.rgb;
    }
    let over = mix(f.horizon.rgb, f.zenith.rgb, min(sqrt(max(d.z, 0.0)), 1.0));
    let under = mix(f.horizon.rgb, f.ground.rgb, min(max(-d.z, 0.0) * 6.0, 1.0));
    let sharp = mix(under, over, smoothstep(-blur, blur, d.z + 1e-5));
    return sharp;
}

fn world_around(n: vec3f) -> vec3f {
    if f.horizon.w > 1.5 {
        return soft_light(n, 6);
    }
    if f.horizon.w < 0.5 {
        return f.horizon.rgb;
    }
    let over = mix(f.horizon.rgb, f.zenith.rgb, 0.67);
    let under = mix(f.horizon.rgb, f.ground.rgb, 0.92);
    return mix(under, over, 0.5 + 0.5 * n.z);
}

// How much of a lamp's light the fibres of cloth send back, for a sheen of white. As the render.
fn fuzz(rough: f32, nl: f32, nv: f32, nh: f32) -> f32 {
    let a = max(rough * rough, 0.005);
    let spread = (2.0 + 1.0 / a) * pow(max(1.0 - nh * nh, 0.0), 0.5 / a) / (2.0 * PI);
    return spread / (4.0 * (nl + nv - nl * nv));
}

// The same for light from everywhere: a fit of its integral, within 0.11 of it.
fn fuzz_all(rough: f32, nv: f32) -> f32 {
    let r = max(rough, 0.15);
    let k = 0.514 - 1.194 * r + (2.717 * r - 3.098 - 0.7 / (r + 0.1)) * nv
        + (0.181 * r - 0.305) * nv * nv;
    return min(exp(k), 1.0);
}

// Karis' fit of what a surface that shines reflects of a world of one colour.
fn shine_all(rough: f32, nv: f32) -> vec2f {
    let r = rough * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
    let a004 = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    return vec2f(-1.04, 1.04) * a004 + r.zw;
}

// Spread and shadowing of a rough surface under a lamp.
fn gloss(a2: f32, nl: f32, nv: f32, nh: f32) -> f32 {
    let q = nh * nh * (a2 - 1.0) + 1.0;
    let hide = 0.5 / max(mix(2.0 * nl * nv, nl + nv, sqrt(a2)), 1e-4);
    return a2 / (PI * q * q) * hide;
}

// What a surface is like at a point.
struct Look {
    base: vec4f,
    glow: vec3f,
    rough: f32,
    metal: f32,
    n: vec3f,
    coat_n: vec3f,
    coat: vec4f,
    sheen: vec4f,
    open: f32, // how much of the world shines on it
}

// From the numbers and pictures of the material.
fn plain(p: Point, v: vec3f) -> Look {
    var n = seen(p, v);
    let coat_n = n;
    var base = m.base;
    if m.has.x > 0.5 {
        base *= textureSample(base_t, base_s, placed(p.uv, 0));
    }
    var rough = m.rough.x;
    var metal = m.rough.y;
    if m.has.y > 0.5 {
        let t = textureSample(rough_t, rough_s, placed(p.uv, 1));
        rough *= t.g;
        metal *= t.b;
    }
    if m.has.z > 0.5 {
        let t = textureSample(normal_t, normal_s, placed(p.uv, 2)).xyz * 2.0 - 1.0;
        // The directions in which U and V grow, from how both change between pixels.
        let dx = dpdx(p.world);
        let dy = dpdy(p.world);
        let ux = dpdx(p.uv);
        let uy = dpdy(p.uv);
        let a = cross(dy, n);
        let b = cross(n, dx);
        let u = a * ux.x + b * uy.x;
        let w = a * ux.y + b * uy.y;
        let big = max(dot(u, u), dot(w, w));
        if big > 0.0 {
            // As the pixels go down where the axes go up, the frame comes out turned over when
            // the surface is seen from behind.
            let k = inverseSqrt(big) * m.rough.w * select(1.0, -1.0, dot(cross(dx, dy), n) < 0.0);
            n = normalize(n * max(t.z, 0.01) + (u * t.x + w * t.y) * k);
        }
    }
    var glow = m.emission.rgb;
    if m.has.w > 0.5 {
        glow *= textureSample(glow_t, glow_s, placed(p.uv, 3)).rgb;
    }
    var open = 1.0;
    if m.more.z > 0.5 {
        open = textureSample(shade_t, shade_s, placed(p.uv, 4)).r;
    }
    return Look(base, glow, rough, metal, n, coat_n, m.coat, m.sheen, open);
}

@fragment
fn material(p: Point) -> @location(0) vec4f {
    let v = towards_eye(p.world);
    return lit(p, v, plain(p, v));
}

fn lit(p: Point, v: vec3f, look: Look) -> vec4f {
    let base = look.base;
    let rough = look.rough;
    let metal = look.metal;
    let n = look.n;
    let coat_n = look.coat_n;
    let coat = look.coat;
    let sheen = look.sheen;
    if m.emission.w > 0.5 && m.emission.w < 1.5 && base.a < m.move_[0].z {
        discard;
    }
    let a = max(rough * rough, 0.002);
    let head_on = mix(vec3f(m.rough.z), base.rgb, metal);
    let matte = base.rgb * (1.0 - metal);
    let nv = max(dot(n, v), 1e-3);
    let has_coat = coat.x > 0.0;
    let has_sheen = max(sheen.r, max(sheen.g, sheen.b)) > 0.0;
    let ca = max(coat.y * coat.y, 0.002);
    let cv = max(dot(coat_n, v), 1e-3);
    let under = 1.0 - max(sheen.r, max(sheen.g, sheen.b)) * fuzz_all(sheen.w, nv);
    let through = 1.0 - coat.x * (0.04 + 0.96 * pow(1.0 - cv, 5.0));
    var light = look.glow * through;
    for (var i = 0; i < i32(f.size.w); i++) {
        let s = f.lamps[i];
        var l = -s.ahead.xyz;
        var power = s.color.rgb;
        var wide = s.ahead.w;
        if s.at.w > 0.5 {
            let to = s.at.xyz - p.world;
            let d2 = max(dot(to, to), 1e-6);
            l = to / sqrt(d2);
            let c = dot(-l, s.ahead.xyz);
            if s.at.w > 1.5 {
                power *= max(c, 0.0) / PI;
            } else {
                power *= 1.0 / (4.0 * PI);
                if s.cone.x < 1.5 {
                    power *= smoothstep(s.cone.x, max(s.cone.y, s.cone.x + 1e-4), c);
                }
            }
            power /= d2 + s.ahead.w * 0.5;
            wide = s.ahead.w / d2;
        }
        let h = normalize(l + v);
        let cl = dot(coat_n, l);
        if has_coat && cl > 0.0 {
            let ch = max(dot(coat_n, h), 0.0);
            let edge = coat.x * (0.04 + 0.96 * pow(1.0 - max(dot(v, h), 0.0), 5.0));
            light += power * cl * edge * gloss(min(ca * ca + wide * 0.08, 1.0), cl, cv, ch);
        }
        let nl = dot(n, l);
        if nl <= 0.0 {
            continue;
        }
        // A large lamp makes a large shine: as if the surface were rougher, and as bright in all.
        let a2 = min(a * a + wide * 0.08, 1.0);
        let nh = max(dot(n, h), 0.0);
        let edge = head_on + (1.0 - head_on) * pow(1.0 - max(dot(v, h), 0.0), 5.0);
        var body = matte / PI * (1.0 - edge) + gloss(a2, nl, nv, nh) * edge;
        if has_sheen {
            body = body * under + sheen.rgb * fuzz(sheen.w, nl, nv, nh);
        }
        light += power * nl * body * through;
    }
    // What the world gives.
    let ab = shine_all(rough, nv);
    let shine = head_on * ab.x + ab.y;
    let mirror = world_mirror(reflect(-v, n), n, rough);
    var body = world_around(n) * matte * (1.0 - shine) + mirror * shine;
    if has_sheen {
        body = body * under + world_around(n) * sheen.rgb * fuzz_all(sheen.w, nv);
    }
    light += body * through * look.open;
    if has_coat {
        let c = shine_all(coat.y, cv);
        let seen_in = world_mirror(reflect(-v, coat_n), coat_n, coat.y);
        light += coat.x * seen_in * (0.04 * c.x + c.y) * look.open;
    }
    let alpha = select(1.0, base.a, m.emission.w > 1.5);
    return vec4f(tone(light), alpha);
}

// One colour, for the faces that are selected.
@vertex
fn flat_surface(@location(0) at: vec3f) -> @builtin(position) vec4f {
    return nearer(f.to_clip * o.place * vec4f(at, 1.0), 0.0006);
}

@fragment
fn flat_color() -> @location(0) vec4f {
    return o.tint;
}

// A little towards the eye, so that lines are not lost in the surface they are on.
fn nearer(c: vec4f, by: f32) -> vec4f {
    if f.eye.w > 0.5 {
        return vec4f(c.xy, c.z + by * 0.002, c.w);
    }
    return vec4f(c.xy, c.z * (1.0 + by), c.w);
}

struct Ink {
    @builtin(position) clip: vec4f,
    @location(0) color: vec4f,
    @location(1) @interpolate(linear) at: vec2f,
    @location(2) @interpolate(flat) half: vec2f, // length and thickness, in pixels
}

@vertex
fn capsule(
    @builtin(vertex_index) i: u32,
    @location(0) a: vec3f,
    @location(1) thick: f32,
    @location(2) b: vec3f,
    @location(3) color: vec4f,
) -> Ink {
    var p: Ink;
    p.color = color * o.tint;
    var ca = f.to_clip * o.place * vec4f(a, 1.0);
    var cb = f.to_clip * o.place * vec4f(b, 1.0);
    // Cut where it goes behind the eye.
    let near = max(ca.z, 1e-6);
    if f.eye.w < 0.5 {
        if ca.w < near && cb.w < near {
            p.clip = vec4f(2.0, 2.0, 2.0, 1.0);
            return p;
        }
        if ca.w < near {
            ca = mix(ca, cb, (near - ca.w) / (cb.w - ca.w));
        } else if cb.w < near {
            cb = mix(cb, ca, (near - cb.w) / (ca.w - cb.w));
        }
    }
    let half = f.size.xy * 0.5;
    let pa = ca.xy / ca.w * half;
    let pb = cb.xy / cb.w * half;
    let long = distance(pa, pb);
    let along = select(vec2f(1.0, 0.0), (pb - pa) / max(long, 1e-6), long > 1e-3);
    let across = vec2f(-along.y, along.x);
    let r = thick * f.size.z * 0.5 + 0.5;
    let end = (i & 1u) == 1u;
    let side = select(-1.0, 1.0, (i & 2u) == 2u);
    let out = select(-r, r, end);
    let c = nearer(select(ca, cb, end), 0.0015);
    p.at = vec2f(select(-r, long + r, end), side * r);
    p.half = vec2f(long, r);
    p.clip = vec4f(c.xy + (along * out + across * side * r) / half * c.w, c.z, c.w);
    return p;
}

@fragment
fn ink(p: Ink) -> @location(0) vec4f {
    let x = clamp(p.at.x, 0.0, p.half.x);
    let d = distance(p.at, vec2f(x, 0.0));
    let cover = clamp(p.half.y - d, 0.0, 1.0);
    if cover <= 0.0 {
        discard;
    }
    return vec4f(p.color.rgb, p.color.a * cover);
}

struct Floor {
    @builtin(position) clip: vec4f,
    @location(0) at: vec2f,
}

@vertex
fn floor_(@builtin(vertex_index) i: u32) -> Floor {
    var p: Floor;
    let far = f.plane_u.w * 60.0;
    let corner = vec2f(select(-1.0, 1.0, (i & 1u) == 1u), select(-1.0, 1.0, (i & 2u) == 2u));
    // Around where the eye looks, by whole squares so that they do not swim.
    let square = f.plane_u.w;
    let mid = floor(f.plane_v.w * vec2f(dot(f.eye.xyz, f.plane_u.xyz), dot(f.eye.xyz, f.plane_v.xyz)) / square) * square;
    p.at = mid + corner * far;
    p.clip = f.to_clip * vec4f(f.plane_u.xyz * p.at.x + f.plane_v.xyz * p.at.y, 1.0);
    // In front of a floor that is where the grid is.
    p.clip.z = p.clip.z * 1.001 + f.eye.w * 1e-5;
    return p;
}

fn lines(at: vec2f, square: f32, thick: f32) -> f32 {
    let w = max(fwidth(at), vec2f(1e-9));
    let d = abs(fract(at / square - 0.5) - 0.5) * square / w;
    let on = clamp(vec2f(thick * f.size.z * 0.5 + 0.5) - d, vec2f(0.0), vec2f(1.0));
    // Where squares are smaller than pixels there is only noise.
    let clear = 1.0 - smoothstep(vec2f(0.12), vec2f(0.4), w / square);
    return max(on.x * clear.x, on.y * clear.y);
}

@fragment
fn grid(p: Floor) -> @location(0) vec4f {
    let world = f.plane_u.xyz * p.at.x + f.plane_v.xyz * p.at.y;
    let square = f.plane_u.w;
    let small = lines(p.at, square * 0.1, 1.0) * 0.45;
    let large = lines(p.at, square, 1.0);
    let w = max(fwidth(p.at), vec2f(1e-9));
    let axis = clamp(vec2f(f.size.z * 0.75 + 0.5) - abs(p.at) / w, vec2f(0.0), vec2f(1.0));
    let away = distance(world, f.eye.xyz) / (square * 50.0);
    var fade = 1.0;
    if f.eye.w < 0.5 {
        let n = cross(f.plane_u.xyz, f.plane_v.xyz);
        let low = abs(dot(normalize(f.eye.xyz - world), n));
        fade = smoothstep(1.0, 0.25, away) * smoothstep(0.0, 0.12, low);
    }
    var c = vec4f(f.grid.rgb, f.grid.a * max(small, large));
    // The line where V is 0 is the first axis.
    c = mix(c, vec4f(f.axis_x.rgb, 1.0), axis.y);
    c = mix(c, vec4f(f.axis_y.rgb, 1.0), axis.x);
    c.a *= fade;
    if c.a < 0.003 {
        discard;
    }
    return c;
}

@fragment
fn mask() -> @location(0) vec4f {
    return o.tint;
}

@vertex
fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(select(-1.0, 3.0, i == 1u), select(-1.0, 3.0, i == 2u), 0.0, 1.0);
}

@group(1) @binding(0) var chosen: texture_2d<f32>;

// A line around what the mask covers: the accent around the active object, a paler one around the
// others.
@fragment
fn outline(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let here = textureLoad(chosen, vec2i(at.xy), 0).r;
    let size = vec2i(f.size.xy);
    let r = i32(ceil(1.5 * f.size.z));
    var most = 0.0;
    var near = 1e6;
    for (var y = -r; y <= r; y++) {
        for (var x = -r; x <= r; x++) {
            let q = vec2i(at.xy) + vec2i(x, y);
            if any(q < vec2i(0)) || any(q >= size) {
                continue;
            }
            let v = textureLoad(chosen, q, 0).r;
            if v > 0.1 && abs(v - here) > 0.1 {
                most = max(most, v);
                near = min(near, length(vec2f(f32(x), f32(y))));
            }
        }
    }
    // Only outside, or between two of them.
    if most == 0.0 || here > most {
        discard;
    }
    let cover = clamp(1.5 * f.size.z + 0.5 - near, 0.0, 1.0);
    let c = select(mix(f.accent.rgb, vec3f(0.5), 0.45), f.accent.rgb, most > 0.75);
    return vec4f(c, cover);
}
