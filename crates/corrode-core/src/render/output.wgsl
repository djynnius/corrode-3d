// Final pass: exposure, then the view transform that turns scene light in
// ACEScg into values for a display.

const TONE_NONE: u32 = 0u;
const TONE_NEUTRAL: u32 = 1u;
const TONE_ACES: u32 = 2u;

const ENCODING_DISPLAY: u32 = 0u;
const ENCODING_ACESCCT: u32 = 1u;
const ENCODING_LOGC3: u32 = 2u;
const ENCODING_LOGC4: u32 = 3u;
const ENCODING_SLOG3: u32 = 4u;
const ENCODING_LOG3G10: u32 = 5u;

const TRANSFER_SRGB: u32 = 0u;
const TRANSFER_GAMMA_2_4: u32 = 1u;

struct Output {
    // Multiplier applied to scene light before the view transform.
    exposure: f32,
    tone_mapping: u32,
    // How display-linear values are encoded for the display.
    transfer: u32,
    // 1 when the target applies the sRGB curve itself on writing.
    target_encodes_srgb: u32,
    // Linear display primaries from ACEScg, adapting the white point.
    display_from_working: mat3x3<f32>,
    ap0_from_ap1: mat3x3<f32>,
    ap1_from_ap0: mat3x3<f32>,
    rrt_saturation: mat3x3<f32>,
    xyz_from_ap1: mat3x3<f32>,
    // The end of the ACES output transform folded into one matrix: back to
    // AP1, desaturate, then to the display's primaries and white point.
    display_from_dimmed_xyz: mat3x3<f32>,
    // The recording camera's primaries from ACEScg, for a log encoding.
    camera_from_working: mat3x3<f32>,
    // The input a show LUT's first entry stands for.
    lut_min: vec3<f32>,
    // How the picture is written: for the display, or as a camera's log.
    encoding: u32,
    // One over the span of the LUT's input range.
    lut_scale: vec3<f32>,
    // Entries along a side of the show LUT; 0 when there is none.
    lut_size: f32,
}

@group(0) @binding(0) var<uniform> output: Output;
@group(0) @binding(1) var scene_color: texture_2d<f32>;
@group(1) @binding(0) var show_lut: texture_3d<f32>;
@group(1) @binding(1) var show_lut_sampler: sampler;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the whole picture.
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

// ---------------------------------------------------------------------------
// Khronos PBR Neutral tone mapper. Colours below 0.8 pass through almost
// unchanged, so base colours match their materials; brighter values are
// compressed towards white without shifting hue.

fn pbr_neutral(input: vec3<f32>) -> vec3<f32> {
    let start_compression = 0.8 - 0.04;
    let desaturation = 0.15;

    let low = min(input.r, min(input.g, input.b));
    var offset = 0.04;
    if (low < 0.08) {
        offset = low - 6.25 * low * low;
    }
    var color = input - offset;

    let peak = max(color.r, max(color.g, color.b));
    if (peak < start_compression) {
        return color;
    }

    let d = 1.0 - start_compression;
    let new_peak = 1.0 - d * d / (peak + d - start_compression);
    color *= new_peak / peak;

    let g = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
    return mix(color, vec3<f32>(new_peak), g);
}

// ---------------------------------------------------------------------------
// ACES 1.3 Reference Rendering Transform and Output Device Transform for a
// 100 nit display in a dim room, following the Academy's CTL reference
// (RRT.ctl and ODT.Academy.sRGB_100nits_dim.ctl) step by step.

const LOG10_E: f32 = 0.4342944819;

fn log10(x: f32) -> f32 {
    return log(x) * LOG10_E;
}

fn pow10(x: f32) -> f32 {
    return pow(10.0, x);
}

// One piece of a quadratic B-spline through three coefficients.
fn spline_piece(c0: f32, c1: f32, c2: f32, t: f32) -> f32 {
    return t * t * (0.5 * c0 - c1 + 0.5 * c2) + t * (c1 - c0) + 0.5 * (c0 + c1);
}

// The RRT tone scale (segmented_spline_c5_fwd with RRT_PARAMS). Maps scene
// values to luminance in nits on a notional 10000 nit display.
fn rrt_tone_scale(x: f32) -> f32 {
    var low = array<f32, 6>(-4.0, -4.0, -3.1573765773, -0.4852499958, 1.8477324706, 1.8477324706);
    var high = array<f32, 6>(-0.7185482425, 2.0810307172, 3.6681241237, 4.0, 4.0, 4.0);
    // log10 of 0.18 * 2^-15, 0.18 and 0.18 * 2^18.
    let min_x = -5.2601774;
    let mid_x = -0.7447275;
    let max_x = 4.6738124;

    let log_x = log10(max(x, 5.96046448e-8));
    var log_y: f32;
    if (log_x <= min_x) {
        log_y = -4.0;
    } else if (log_x < mid_x) {
        let knot = 3.0 * (log_x - min_x) / (mid_x - min_x);
        let j = min(u32(knot), 2u);
        log_y = spline_piece(low[j], low[j + 1u], low[j + 2u], knot - f32(j));
    } else if (log_x < max_x) {
        let knot = 3.0 * (log_x - mid_x) / (max_x - mid_x);
        let j = min(u32(knot), 2u);
        log_y = spline_piece(high[j], high[j + 1u], high[j + 2u], knot - f32(j));
    } else {
        log_y = 4.0;
    }
    return pow10(log_y);
}

// The 48 nit output tone scale (segmented_spline_c9_fwd with ODT_48nits).
fn odt_tone_scale(x: f32) -> f32 {
    var low = array<f32, 10>(
        -1.6989700043, -1.6989700043, -1.4779, -1.2291, -0.8648,
        -0.4480, 0.00518, 0.4511080334, 0.9113744414, 0.9113744414,
    );
    var high = array<f32, 10>(
        0.5154386965, 0.8470437783, 1.1358, 1.3802, 1.5197,
        1.5985, 1.6467, 1.6746091357, 1.6878733390, 1.6878733390,
    );
    // log10 of the RRT tone scale at 0.18 * 2^-6.5, 0.18 and 0.18 * 2^6.5,
    // which are 0.0028798932, 4.8 and 1005.7193595.
    let min_x = -2.5406236;
    let mid_x = 0.6812412;
    let max_x = 3.0024768;
    // log10 of 0.02 and 48 nits.
    let min_y = -1.6989700;
    let max_y = 1.6812412;

    let log_x = log10(max(x, 5.96046448e-8));
    var log_y: f32;
    if (log_x <= min_x) {
        log_y = min_y;
    } else if (log_x < mid_x) {
        let knot = 7.0 * (log_x - min_x) / (mid_x - min_x);
        let j = min(u32(knot), 6u);
        log_y = spline_piece(low[j], low[j + 1u], low[j + 2u], knot - f32(j));
    } else if (log_x < max_x) {
        let knot = 7.0 * (log_x - mid_x) / (max_x - mid_x);
        let j = min(u32(knot), 6u);
        log_y = spline_piece(high[j], high[j + 1u], high[j + 2u], knot - f32(j));
    } else {
        log_y = log_x * 0.04 + (max_y - 0.04 * max_x);
    }
    return pow10(log_y);
}

// The "glow" and "red modifier" steps at the start of the RRT. Takes and
// returns ACES2065-1.
fn rrt_sweeteners(input: vec3<f32>) -> vec3<f32> {
    var aces = input;

    let highest = max(aces.r, max(aces.g, aces.b));
    let lowest = min(aces.r, min(aces.g, aces.b));
    let saturation = (max(highest, 1e-10) - max(lowest, 1e-10)) / max(highest, 1e-2);

    // A luminance-like measure that also grows with how colourful the value is.
    let chroma = sqrt(max(
        aces.b * (aces.b - aces.g) + aces.g * (aces.g - aces.r) + aces.r * (aces.r - aces.b),
        0.0,
    ));
    let yc = (aces.r + aces.g + aces.b + 1.75 * chroma) / 3.0;

    // Glow: lift dark, saturated colours a little.
    let x = (saturation - 0.4) / 0.2;
    let t = max(1.0 - abs(x * 0.5), 0.0);
    let s = (1.0 + sign(x) * (1.0 - t * t)) * 0.5;
    let glow_gain = 0.05 * s;
    let glow_mid = 0.08;
    var glow = 0.0;
    if (yc <= glow_mid * 2.0 / 3.0) {
        glow = glow_gain;
    } else if (yc < glow_mid * 2.0) {
        glow = glow_gain * (glow_mid / yc - 0.5);
    }
    aces *= 1.0 + glow;

    // Red modifier: pull saturated reds towards a pivot. Greys have no hue
    // and are left alone.
    var hue_weight = 0.0;
    if (!(aces.r == aces.g && aces.g == aces.b)) {
        // Hue in degrees, from -180 to 180, with red at 0.
        let hue = degrees(atan2(sqrt(3.0) * (aces.g - aces.b), 2.0 * aces.r - aces.g - aces.b));
        let width = 135.0;
        if (hue > -width * 0.5 && hue < width * 0.5) {
            let knot = (hue + width * 0.5) * 4.0 / width;
            let j = u32(knot);
            let u = knot - f32(j);
            let u2 = u * u;
            let u3 = u2 * u;
            if (j == 0u) {
                hue_weight = u3 / 6.0;
            } else if (j == 1u) {
                hue_weight = (-3.0 * u3 + 3.0 * u2 + 3.0 * u + 1.0) / 6.0;
            } else if (j == 2u) {
                hue_weight = (3.0 * u3 - 6.0 * u2 + 4.0) / 6.0;
            } else if (j == 3u) {
                hue_weight = (-u3 + 3.0 * u2 - 3.0 * u + 1.0) / 6.0;
            }
            hue_weight *= 1.5;
        }
    }
    aces.r += hue_weight * saturation * (0.03 - aces.r) * (1.0 - 0.82);

    return max(aces, vec3<f32>(0.0));
}

// ACEScg in, linear display values out, in the range 0 to 1.
fn aces_output_transform(acescg: vec3<f32>) -> vec3<f32> {
    // Reference Rendering Transform.
    let aces = rrt_sweeteners(output.ap0_from_ap1 * acescg);
    var rgb = max(output.ap1_from_ap0 * aces, vec3<f32>(0.0));
    rgb = output.rrt_saturation * rgb;
    rgb = vec3<f32>(rrt_tone_scale(rgb.r), rrt_tone_scale(rgb.g), rrt_tone_scale(rgb.b));

    // Output Device Transform. The reference converts to ACES2065-1 and back
    // between the two halves, which cancels out.
    rgb = vec3<f32>(odt_tone_scale(rgb.r), odt_tone_scale(rgb.g), odt_tone_scale(rgb.b));
    // From nits on a 48 nit cinema screen with 0.02 nit black to 0..1.
    rgb = (rgb - 0.02) / (48.0 - 0.02);

    // A dim room rather than a dark cinema: raise luminance by a small gamma,
    // keeping chromaticity.
    var xyz = output.xyz_from_ap1 * rgb;
    let luminance = max(xyz.y, 0.0);
    var scale = 0.0;
    if (luminance > 0.0) {
        scale = pow(luminance, 0.9811) / luminance;
    }
    xyz *= scale;

    return clamp(output.display_from_dimmed_xyz * xyz, vec3<f32>(0.0), vec3<f32>(1.0));
}

// ---------------------------------------------------------------------------

fn srgb_encode(linear: vec3<f32>) -> vec3<f32> {
    let low = linear * 12.92;
    let high = 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, linear <= vec3<f32>(0.0031308));
}

fn srgb_decode(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = pow((encoded + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, encoded <= vec3<f32>(0.04045));
}

// ---------------------------------------------------------------------------
// Camera log curves, as each maker publishes them. Scene light in, with
// 0.18 a grey card; code values out. They match `grade::Encoding::encode`.

fn log_curve(x: f32) -> f32 {
    if (output.encoding == ENCODING_ACESCCT) {
        if (x <= 0.0078125) {
            return 10.5402377416545 * x + 0.0729055341958355;
        }
        return (log2(x) + 9.72) / 17.52;
    }
    if (output.encoding == ENCODING_LOGC3) {
        if (x > 0.010591) {
            return 0.247190 * log10(5.555556 * x + 0.052272) + 0.385537;
        }
        return 5.367655 * x + 0.092809;
    }
    if (output.encoding == ENCODING_LOGC4) {
        // a = (2^18 - 16) / 117.45, b = 928 / 1023, c = 95 / 1023, and the
        // slope s and start t of the straight piece below black.
        let a = 2231.8263090676884;
        let b = 0.9071358748778104;
        let c = 0.09286412512218964;
        let s = 0.1135972086105891;
        let t = -0.01805699611991131;
        if (x >= t) {
            return (log2(a * x + 64.0) - 6.0) / 14.0 * b + c;
        }
        return (x - t) / s;
    }
    if (output.encoding == ENCODING_SLOG3) {
        if (x >= 0.01125) {
            return (420.0 + log10((x + 0.01) / 0.19) * 261.5) / 1023.0;
        }
        return (x * (171.2102946929 - 95.0) / 0.01125 + 95.0) / 1023.0;
    }
    // Log3G10.
    let lifted = x + 0.01;
    if (lifted < 0.0) {
        return lifted * 15.1927;
    }
    return 0.224282 * log10(155.975327 * lifted + 1.0);
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let scene = max(
        textureLoad(scene_color, vec2<i32>(position.xy), 0).rgb * output.exposure,
        vec3<f32>(0.0),
    );

    var encoded: vec3<f32>;
    if (output.encoding != ENCODING_DISPLAY) {
        // Written as the camera would record it: no tone curve.
        let camera = output.camera_from_working * scene;
        encoded = vec3<f32>(log_curve(camera.r), log_curve(camera.g), log_curve(camera.b));
    } else {
        encoded = for_display(scene);
    }
    if (output.lut_size > 0.0) {
        // Entries sit at the middles of the texture's cells.
        let unit = clamp(
            (encoded - output.lut_min) * output.lut_scale,
            vec3<f32>(0.0),
            vec3<f32>(1.0),
        );
        let at = (unit * (output.lut_size - 1.0) + 0.5) / output.lut_size;
        encoded = textureSampleLevel(show_lut, show_lut_sampler, at, 0.0).rgb;
    }
    encoded = clamp(encoded, vec3<f32>(0.0), vec3<f32>(1.0));
    // A target with an sRGB format applies that curve itself, so undo it
    // first to arrive at the encoded value we want.
    if (output.target_encodes_srgb != 0u) {
        encoded = srgb_decode(encoded);
    }
    return vec4<f32>(encoded, 1.0);
}

// Scene light to values for the display: tone curve, then its encoding.
fn for_display(scene: vec3<f32>) -> vec3<f32> {
    var display: vec3<f32>;
    if (output.tone_mapping == TONE_ACES) {
        display = aces_output_transform(scene);
    } else {
        display = output.display_from_working * scene;
        if (output.tone_mapping == TONE_NEUTRAL) {
            display = pbr_neutral(max(display, vec3<f32>(0.0)));
        }
        display = clamp(display, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    var encoded: vec3<f32>;
    if (output.transfer == TRANSFER_GAMMA_2_4) {
        encoded = pow(display, vec3<f32>(1.0 / 2.4));
    } else {
        encoded = srgb_encode(display);
    }
    return encoded;
}
