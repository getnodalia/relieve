// SPDX-License-Identifier: MIT OR Apache-2.0
// The nodes of a material. The steps are those of `relieve_scene::nodes`, one by one, and a test
// compares the two: change both. The names of the steps (OP_…) come from there.

// Four numbers: where the steps begin and how many there are, for the surface and for its relief;
// four: where their fixed numbers begin, and what holds the relief; twelve: what holds each part of
// the surface; then the steps, three each, and the fixed numbers.
@group(3) @binding(0) var<storage, read> code: array<vec4u>;
@group(3) @binding(1) var picture0: texture_2d<f32>;
@group(3) @binding(2) var picture1: texture_2d<f32>;
@group(3) @binding(3) var picture2: texture_2d<f32>;
@group(3) @binding(4) var picture3: texture_2d<f32>;
@group(3) @binding(5) var picture4: texture_2d<f32>;
@group(3) @binding(6) var picture5: texture_2d<f32>;
@group(3) @binding(7) var picture6: texture_2d<f32>;
@group(3) @binding(8) var picture7: texture_2d<f32>;
@group(3) @binding(9) var sampler0: sampler;
@group(3) @binding(10) var sampler1: sampler;
@group(3) @binding(11) var sampler2: sampler;
@group(3) @binding(12) var sampler3: sampler;
@group(3) @binding(13) var sampler4: sampler;
@group(3) @binding(14) var sampler5: sampler;
@group(3) @binding(15) var sampler6: sampler;
@group(3) @binding(16) var sampler7: sampler;

const FIXED = 65536u;
const NOTHING = 0xffffffffu;
const FAR = 1e6;
const TAU = 6.2831855;
const LUMA = vec3f(0.2126, 0.7152, 0.0722);

struct Spot {
    uv: vec2f,
    object: vec3f,
    whole: vec3f,
    normal: vec3f,
    facing: f32,
    // How far each goes from a pixel to the next.
    wide: vec3f,
}

var<private> held: array<vec3f, 48>;
// How far what a register holds goes from a pixel to the next, for the sharpness of pictures.
var<private> wide: array<f32, 48>;
var<private> fixed_at: u32;

fn take(a: u32) -> vec3f {
    if (a & FIXED) == 0u {
        return held[min(a, 47u)];
    }
    return bitcast<vec4f>(code[fixed_at + (a & 65535u)]).xyz;
}

fn width_of(a: u32) -> f32 {
    if (a & FIXED) == 0u {
        return wide[min(a, 47u)];
    }
    return 0.0;
}

fn picture(which: u32, uv: vec2f, w: f32) -> vec4f {
    let p = vec2f(uv.x, 1.0 - uv.y);
    switch which {
        case 0u: { return textureSampleLevel(picture0, sampler0, p, level(textureDimensions(picture0), w)); }
        case 1u: { return textureSampleLevel(picture1, sampler1, p, level(textureDimensions(picture1), w)); }
        case 2u: { return textureSampleLevel(picture2, sampler2, p, level(textureDimensions(picture2), w)); }
        case 3u: { return textureSampleLevel(picture3, sampler3, p, level(textureDimensions(picture3), w)); }
        case 4u: { return textureSampleLevel(picture4, sampler4, p, level(textureDimensions(picture4), w)); }
        case 5u: { return textureSampleLevel(picture5, sampler5, p, level(textureDimensions(picture5), w)); }
        case 6u: { return textureSampleLevel(picture6, sampler6, p, level(textureDimensions(picture6), w)); }
        default: { return textureSampleLevel(picture7, sampler7, p, level(textureDimensions(picture7), w)); }
    }
}

fn level(size: vec2u, w: f32) -> f32 {
    return max(log2(max(w * f32(max(size.x, size.y)), 1e-6)), 0.0);
}

fn power(a: f32, b: f32) -> f32 {
    if a <= 0.0 {
        return 0.0;
    }
    return pow(a, b);
}

fn turned(q: vec3f, by: vec3f) -> vec3f {
    let s = sin(by * (TAU / 360.0));
    let c = cos(by * (TAU / 360.0));
    var p = vec3f(q.x, q.y * c.x - q.z * s.x, q.y * s.x + q.z * c.x);
    p = vec3f(p.x * c.y + p.z * s.y, p.y, p.z * c.y - p.x * s.y);
    return vec3f(p.x * c.z - p.y * s.z, p.x * s.z + p.y * c.z, p.z);
}

fn math(how: u32, a: f32, b: f32) -> f32 {
    switch how {
        case 0u: { return a + b; }
        case 1u: { return a - b; }
        case 2u: { return a * b; }
        case 3u: {
            if b == 0.0 { return 0.0; }
            return a / b;
        }
        case 4u: { return power(a, b); }
        case 5u: { return min(a, b); }
        case 6u: { return max(a, b); }
        case 7u: { return select(0.0, 1.0, a > b); }
        case 8u: {
            if b == 0.0 { return 0.0; }
            return a - b * floor(a / b);
        }
        case 9u: { return abs(a); }
        case 10u: { return floor(a); }
        case 11u: { return a - floor(a); }
        case 12u: { return sin(TAU * (a - floor(a))); }
        case 13u: { return sqrt(max(a, 0.0)); }
        default: { return 1.0 - a; }
    }
}

fn blend(how: u32, a: vec3f, b: vec3f) -> vec3f {
    switch how {
        case 0u: { return b; }
        case 1u: { return a + b; }
        case 2u: { return max(a - b, vec3f(0.0)); }
        case 3u: { return a * b; }
        case 4u: { return 1.0 - (1.0 - a) * (1.0 - b); }
        case 5u: { return select(1.0 - 2.0 * (1.0 - a) * (1.0 - b), 2.0 * a * b, a < vec3f(0.5)); }
        case 6u: { return min(a, b); }
        case 7u: { return max(a, b); }
        default: { return abs(a - b); }
    }
}

fn ramp(first: u32, count: u32, at: f32, soft: bool) -> vec3f {
    let base = fixed_at + (first & 65535u);
    var a = bitcast<vec4f>(code[base]);
    var c = a.xyz;
    for (var i = 1u; i < count; i++) {
        let b = bitcast<vec4f>(code[base + i]);
        if at >= b.w {
            c = b.xyz;
        } else if at > a.w {
            var t = (at - a.w) / (b.w - a.w);
            if soft {
                t = t * t * (3.0 - 2.0 * t);
            }
            c = a.xyz + (b.xyz - a.xyz) * t;
        }
        a = b;
    }
    return c;
}

fn hued(c: vec3f, by: f32) -> vec3f {
    let most = max(c.x, max(c.y, c.z));
    let span = most - min(c.x, min(c.y, c.z));
    if span <= 0.0 {
        return c;
    }
    var h = (c.x - c.y) / span + 4.0;
    if most == c.x {
        h = (c.y - c.z) / span;
    } else if most == c.y {
        h = (c.z - c.x) / span + 2.0;
    }
    let k = h / 6.0 + by + vec3f(0.0, 2.0 / 3.0, 1.0 / 3.0);
    let q = (k - floor(k)) * 6.0;
    return most - span * (1.0 - clamp(abs(q - 3.0) - 1.0, vec3f(0.0), vec3f(1.0)));
}

fn scattered(p: vec3i) -> vec3f {
    var v = bitcast<vec3u>(p) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3u(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3f(v >> vec3u(8u)) / 16777216.0;
}

fn corner(i: vec3i, o: vec3i, f: vec3f) -> f32 {
    return dot(scattered(i + o) * 2.0 - 1.0, f - vec3f(o));
}

fn noise(p: vec3f) -> f32 {
    let base = floor(p);
    let i = vec3i(base);
    let f = p - base;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let low = mix(
        mix(corner(i, vec3i(0, 0, 0), f), corner(i, vec3i(1, 0, 0), f), u.x),
        mix(corner(i, vec3i(0, 1, 0), f), corner(i, vec3i(1, 1, 0), f), u.x),
        u.y,
    );
    let high = mix(
        mix(corner(i, vec3i(0, 0, 1), f), corner(i, vec3i(1, 0, 1), f), u.x),
        mix(corner(i, vec3i(0, 1, 1), f), corner(i, vec3i(1, 1, 1), f), u.x),
        u.y,
    );
    return mix(low, high, u.z);
}

fn clouds(from_: vec3f, depth: f32, rough: f32) -> f32 {
    var p = from_;
    var sum = 0.0;
    var all_ = 0.0;
    var share = 1.0;
    let detail = clamp(depth, 0.0, 8.0);
    for (var i = 0; i < 9; i++) {
        let part_ = clamp(detail - f32(i) + 1.0, 0.0, 1.0) * share;
        if part_ <= 0.0 {
            break;
        }
        sum += noise(p) * part_;
        all_ += part_;
        share *= rough;
        p = p * 2.0 + 11.3;
    }
    return clamp(0.5 + 0.8 * sum / max(all_, 1e-6), 0.0, 1.0);
}

fn clouds3(p: vec3f, detail: f32, rough: f32) -> vec3f {
    return vec3f(
        clouds(p, detail, rough),
        clouds(p + 57.1, detail, rough),
        clouds(p + 113.9, detail, rough),
    );
}

fn cells(p: vec3f, random: f32, mode: u32) -> vec3f {
    let base = floor(p);
    let i = vec3i(base);
    let f = p - base;
    var first = 8.0;
    var second = 8.0;
    var whose = vec3i(0);
    for (var z = -1; z <= 1; z++) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let o = vec3i(x, y, z);
                let at = vec3f(o) + 0.5 + (scattered(i + o) - 0.5) * random - f;
                let d = dot(at, at);
                if d < first {
                    second = first;
                    first = d;
                    whose = i + o;
                } else if d < second {
                    second = d;
                }
            }
        }
    }
    if mode == 0u {
        return vec3f(sqrt(first));
    }
    if mode == 1u {
        return vec3f(sqrt(second) - sqrt(first));
    }
    return scattered(whose + 71);
}

fn bricks(p: vec3f, a: array<u32, 8>, mode: u32) -> vec3f {
    let width = max(take(a[2]).x, 1e-3);
    let height = max(take(a[3]).x, 1e-3);
    let row = floor(p.y / height);
    let odd = row - 2.0 * floor(row * 0.5);
    let x = p.x / width + 0.5 * odd;
    let col = floor(x);
    let fx = (x - col) * width;
    let fy = p.y - row * height;
    let side = min(min(fx, width - fx), min(fy, height - fy));
    let half = take(a[4]).x * 0.5;
    var joint = 0.0;
    if half > 0.0 {
        joint = 1.0 - clamp((side - half * 0.7) / (half * 0.3), 0.0, 1.0);
    }
    if mode == 1u {
        return vec3f(joint);
    }
    let t = scattered(vec3i(i32(col), i32(row), 7)).x;
    let one = take(a[5]);
    let c = one + (take(a[6]) - one) * t;
    return c + (take(a[7]) - c) * joint;
}

fn work(first: u32, count: u32, consts: u32, s: Spot) {
    fixed_at = consts;
    for (var i = 0u; i < count; i++) {
        let head = code[first + i * 3u];
        let x = code[first + i * 3u + 1u];
        let y = code[first + i * 3u + 2u];
        let mode = head.y;
        let a = take(x.x);
        var w = max(width_of(x.x), max(width_of(x.y), width_of(x.z)));
        var v = vec3f(0.0);
        switch head.x {
            case OP_PLACE: {
                switch mode {
                    case 0u: { v = vec3f(s.uv, 0.0); w = s.wide.x; }
                    case 1u: { v = s.object; w = s.wide.y; }
                    case 2u: { v = s.whole; w = s.wide.z; }
                    default: { v = s.normal; w = 0.0; }
                }
            }
            case OP_MOVE: {
                let scale = take(x.w);
                v = turned(a * scale, take(x.z)) + take(x.y);
                w *= max(abs(scale.x), max(abs(scale.y), abs(scale.z)));
            }
            case OP_FACING: {
                v = vec3f(power(1.0 - clamp(abs(s.facing), 0.0, 1.0), a.x));
            }
            case OP_PICTURE: {
                let c = picture(mode & 255u, a.xy, w);
                v = select(vec3f(c.w), c.xyz, (mode >> 8u) == 0u);
            }
            case OP_NOISE: {
                var p = a * take(x.y).x;
                let detail = take(x.z).x;
                let rough = take(x.w).x;
                let warp = take(y.x).x;
                if warp > 0.0 {
                    p += (clouds3(p + 31.7, detail, rough) - 0.5) * 2.0 * warp;
                }
                if mode == 0u {
                    v = vec3f(clouds(p, detail, rough));
                } else {
                    v = clouds3(p, detail, rough);
                }
            }
            case OP_CELLS: { v = cells(a * take(x.y).x, take(x.z).x, mode); }
            case OP_CHECKER: {
                let p = floor(a * take(x.y).x + 1e-4);
                let n = p.x + p.y + p.z;
                let odd = n - 2.0 * floor(n * 0.5);
                if mode == 1u {
                    v = vec3f(odd);
                } else if odd < 0.5 {
                    v = take(x.z);
                } else {
                    v = take(x.w);
                }
            }
            case OP_BRICKS: {
                let all_ = array<u32, 8>(x.x, x.y, x.z, x.w, y.x, y.y, y.z, y.w);
                v = bricks(a * take(x.y).x, all_, mode);
            }
            case OP_WAVES: {
                let p = a * take(x.y).x;
                var phase = p.x;
                if mode != 0u {
                    phase = length(p.xy);
                }
                let warp = take(x.z).x;
                if warp > 0.0 {
                    phase += (clouds(p, take(x.w).x, 0.5) - 0.5) * warp;
                }
                v = vec3f(0.5 + 0.5 * sin(TAU * (phase - floor(phase))));
            }
            case OP_GRADIENT: {
                if mode == 0u {
                    v = vec3f(clamp(a.x, 0.0, 1.0));
                } else {
                    v = vec3f(clamp(length((a - 0.5) * 2.0), 0.0, 1.0));
                }
            }
            case OP_MATH: { v = vec3f(math(mode, a.x, take(x.y).x)); }
            case OP_MIX: {
                let one = take(x.y);
                v = one + (blend(mode, one, take(x.z)) - one) * clamp(a.x, 0.0, 1.0);
            }
            case OP_RAMP: { v = ramp(x.y, mode & 255u, a.x, (mode >> 8u) != 0u); }
            case OP_RANGE: {
                let start = take(x.y).x;
                let end = take(x.z).x;
                let low = take(x.w).x;
                var t = 0.0;
                if start != end {
                    t = clamp((a.x - start) / (end - start), 0.0, 1.0);
                }
                v = vec3f(low + (take(y.x).x - low) * t);
            }
            case OP_ADJUST: {
                var c = hued(max(a, vec3f(0.0)), take(x.y).x);
                let gray = vec3f(dot(c, LUMA));
                c = (gray + (c - gray) * take(x.z).x) * take(x.w).x;
                v = max((c - 0.18) * take(y.x).x + 0.18, vec3f(0.0));
            }
            case OP_SPLIT: { v = vec3f(a[min(mode, 2u)]); }
            case OP_JOIN: { v = vec3f(a.x, take(x.y).x, take(x.z).x); }
            case OP_GRAY: { v = vec3f(dot(a, LUMA)); }
            case OP_AVERAGE: { v = vec3f((a.x + a.y + a.z) / 3.0); }
            default: {}
        }
        let to = min(head.z, 47u);
        held[to] = clamp(v, vec3f(-FAR), vec3f(FAR));
        wide[to] = w;
    }
}

fn relief(s: Spot) -> f32 {
    work(code[0].z, code[0].w, code[1].y, s);
    return take(code[1].z).x * m.more.y;
}

@fragment
fn material_nodes(p: Point) -> @location(0) vec4f {
    let v = towards_eye(p.world);
    var l = plain(p, v);
    let dx = dpdx(p.world);
    let dy = dpdy(p.world);
    let ux = dpdx(p.uv);
    let uy = dpdy(p.uv);
    let ox = dpdx(p.object);
    let oy = dpdy(p.object);
    var s: Spot;
    s.uv = p.uv;
    s.object = p.object;
    s.whole = (p.object - o.low.xyz) * o.share.xyz;
    s.normal = normalize(select(p.own, cross(ox, oy), dot(p.own, p.own) < 1e-12));
    s.facing = dot(l.n, v);
    s.wide = vec3f(
        max(length(ux), length(uy)),
        max(length(ox), length(oy)),
        max(length(ox * o.share.xyz), length(oy * o.share.xyz)),
    );
    if code[0].w > 0u {
        // How the relief changes from a pixel to the next tells which way the surface leans.
        var sx = s;
        sx.uv += ux;
        sx.object += ox;
        sx.whole += ox * o.share.xyz;
        var sy = s;
        sy.uv += uy;
        sy.object += oy;
        sy.whole += oy * o.share.xyz;
        let here = relief(s);
        let hx = relief(sx) - here;
        let hy = relief(sy) - here;
        let a = cross(dy, l.n);
        let whole_ = dot(dx, a);
        if abs(whole_) > 1e-20 {
            let slope = (a * hx + cross(l.n, dx) * hy) / whole_;
            l.n = normalize(l.n - slope * select(1.0, -1.0, dot(p.normal, v) < 0.0));
        }
    }
    work(code[0].x, code[0].y, code[1].x, s);
    let first = code[2];
    let second = code[3];
    let third = code[4];
    let one = vec3f(1.0);
    let none = vec3f(0.0);
    if first.x != NOTHING {
        l.base = vec4f(clamp(take(first.x), none, one) * m.deep.rgb, l.base.a);
    }
    if first.y != NOTHING {
        l.metal = clamp(take(first.y).x, 0.0, 1.0);
    }
    if first.z != NOTHING {
        l.rough = clamp(take(first.z).x, 0.0, 1.0);
    }
    if first.w != NOTHING {
        l.base.a = clamp(take(first.w).x, 0.0, 1.0) * m.more.x;
    }
    if second.y != NOTHING {
        l.coat.x = clamp(take(second.y).x, 0.0, 1.0);
    }
    if second.z != NOTHING {
        l.coat.y = clamp(take(second.z).x, 0.0, 1.0);
    }
    if second.w != NOTHING {
        l.sheen = vec4f(clamp(take(second.w), none, one), l.sheen.w);
    }
    if third.x != NOTHING {
        l.glow = max(take(third.x), none) * m.deep.w;
    }
    return lit(p, v, l);
}
