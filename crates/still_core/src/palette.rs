pub const STILL_CORE_PALETTE_COLORS: usize = 14;

const HUE_BINS: usize = 24;
const FOREST_ABYSS: [f64; 3] = [7.0, 26.0, 22.0];

#[derive(Clone, Copy, Debug)]
struct Hsl {
    hue: f64,
    saturation: f64,
    lightness: f64,
}

impl Hsl {
    fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        let red = f64::from(red) / 255.0;
        let green = f64::from(green) / 255.0;
        let blue = f64::from(blue) / 255.0;
        let maximum = red.max(green).max(blue);
        let minimum = red.min(green).min(blue);
        let delta = maximum - minimum;
        let lightness = (maximum + minimum) / 2.0;
        if delta == 0.0 {
            return Self {
                hue: 0.0,
                saturation: 0.0,
                lightness,
            };
        }
        let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
        let hue = if maximum == red {
            60.0 * ((green - blue) / delta).rem_euclid(6.0)
        } else if maximum == green {
            60.0 * ((blue - red) / delta + 2.0)
        } else {
            60.0 * ((red - green) / delta + 4.0)
        };
        Self {
            hue: hue.rem_euclid(360.0),
            saturation,
            lightness,
        }
    }

    fn argb32(self) -> u32 {
        let hue = self.hue.rem_euclid(360.0);
        let (red, green, blue) = if self.saturation == 0.0 {
            let value = self.lightness;
            (value, value, value)
        } else {
            let chroma = (1.0 - (2.0 * self.lightness - 1.0).abs()) * self.saturation;
            let x = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
            let (r, g, b) = if hue < 60.0 {
                (chroma, x, 0.0)
            } else if hue < 120.0 {
                (x, chroma, 0.0)
            } else if hue < 180.0 {
                (0.0, chroma, x)
            } else if hue < 240.0 {
                (0.0, x, chroma)
            } else if hue < 300.0 {
                (x, 0.0, chroma)
            } else {
                (chroma, 0.0, x)
            };
            let m = self.lightness - chroma / 2.0;
            (r + m, g + m, b + m)
        };
        argb(255, red * 255.0, green * 255.0, blue * 255.0)
    }
}

fn round_clamp(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

fn argb(alpha: u8, red: f64, green: f64, blue: f64) -> u32 {
    (u32::from(alpha) << 24)
        | (u32::from(round_clamp(red)) << 16)
        | (u32::from(round_clamp(green)) << 8)
        | u32::from(round_clamp(blue))
}

fn with_alpha(color: u32, alpha: f64) -> u32 {
    (color & 0x00ff_ffff) | (u32::from(round_clamp(alpha * 255.0)) << 24)
}

#[derive(Clone, Copy)]
struct HueSeed {
    hue: f64,
    saturation: f64,
    weight: f64,
}

fn tone(hue: f64, saturation: f64, lightness: f64) -> u32 {
    Hsl {
        hue,
        saturation,
        lightness,
    }
    .argb32()
}

fn mix_hue(from: f64, to: f64, amount: f64) -> f64 {
    let mut delta = (to - from + 360.0).rem_euclid(360.0);
    if delta > 180.0 {
        delta -= 360.0;
    }
    (from + delta * amount + 360.0).rem_euclid(360.0)
}

fn wall_warm_delta(cool_hue: f64, warm_hue: f64, accent_hue: f64) -> f64 {
    let forward_warm = (warm_hue - cool_hue + 360.0).rem_euclid(360.0);
    let forward_accent = (accent_hue - cool_hue + 360.0).rem_euclid(360.0);
    let mut delta = if forward_warm > 180.0 {
        forward_warm - 360.0
    } else {
        forward_warm
    };
    if delta < 0.0 && forward_warm <= 200.0 && forward_accent > 0.0 && forward_accent < forward_warm
    {
        delta = forward_warm;
    }
    delta
}

fn advance_hue(from: f64, delta: f64, amount: f64) -> f64 {
    (from + delta * amount + 360.0).rem_euclid(360.0)
}

fn is_cool_hue(hue: f64) -> bool {
    (60.0..=290.0).contains(&hue)
}

fn tonal_companion(hue: f64) -> HueSeed {
    let shift = if (175.0..=260.0).contains(&hue) {
        -6.0
    } else if (60.0..175.0).contains(&hue) {
        6.0
    } else {
        -5.0
    };
    HueSeed {
        hue: (hue + shift + 360.0).rem_euclid(360.0),
        saturation: 0.46,
        weight: 0.2,
    }
}

fn intermediate_companion(cool: f64, warm: f64) -> HueSeed {
    let mut delta = (warm - cool + 360.0).rem_euclid(360.0);
    if delta > 180.0 {
        delta -= 360.0;
    }
    HueSeed {
        hue: (cool + delta * 0.55 + 360.0).rem_euclid(360.0),
        saturation: 0.44,
        weight: 0.1,
    }
}

fn bin_distance(a: usize, b: usize) -> usize {
    let distance = a.abs_diff(b);
    distance.min(HUE_BINS - distance)
}

fn neutral_palette(raw: Hsl) -> [u32; STILL_CORE_PALETTE_COLORS] {
    let hue = raw.hue;
    let accent = tone(hue, 0.035, 0.76);
    [
        tone(hue, 0.025, 0.29),
        tone(hue, 0.022, 0.24),
        tone(hue, 0.020, 0.17),
        tone(hue, 0.018, 0.115),
        tone(hue, 0.014, 0.080),
        with_alpha(tone(hue, 0.025, 0.70), 0.11),
        with_alpha(tone(hue, 0.025, 0.70), 0.0),
        with_alpha(accent, 0.06),
        with_alpha(accent, 0.0),
        with_alpha(accent, 0.07),
        with_alpha(accent, 0.0),
        with_alpha(accent, 0.05),
        with_alpha(accent, 0.0),
        accent,
    ]
}

fn build_palette(
    cool: HueSeed,
    warm: HueSeed,
    accent: HueSeed,
) -> [u32; STILL_CORE_PALETTE_COLORS] {
    let cool_chroma = (0.23 + cool.saturation * 0.20).clamp(0.25, 0.41);
    let warm_chroma = (0.22 + warm.saturation * 0.20).clamp(0.25, 0.39);
    let accent_chroma = (0.20 + accent.saturation * 0.24).clamp(0.24, 0.42);
    let warm_delta = wall_warm_delta(cool.hue, warm.hue, accent.hue);
    let upper_hue = advance_hue(cool.hue, warm_delta, 0.34);
    let middle_hue = advance_hue(cool.hue, warm_delta, 0.64);
    let lower_hue = advance_hue(cool.hue, warm_delta, 0.86);
    let accent_hue = mix_hue(accent.hue, warm.hue, 0.34);
    let accent_saturation = (accent_chroma + warm.saturation * 0.12).clamp(0.32, 0.54);
    let display_accent = tone(accent_hue, accent_saturation, 0.745);
    let cool_glow = tone(cool.hue, (cool_chroma + 0.08).clamp(0.30, 0.52), 0.58);
    let warm_glow = tone(warm.hue, (warm_chroma + 0.06).clamp(0.30, 0.50), 0.57);
    let ring_tint = tone(
        advance_hue(cool.hue, warm_delta, 0.52),
        ((cool_chroma + warm_chroma) * 0.36).clamp(0.22, 0.34),
        0.74,
    );
    let top = tone(cool.hue, cool_chroma, 0.365);
    let upper = tone(
        upper_hue,
        cool_chroma + (warm_chroma - cool_chroma) * 0.30,
        0.310,
    );
    let middle = tone(
        middle_hue,
        warm_chroma + (cool_chroma - warm_chroma) * 0.18,
        0.250,
    );
    let lower = tone(lower_hue, warm_chroma * 0.92, 0.190);
    let abyss_source = tone(lower_hue, warm_chroma * 0.86, 0.128);
    let abyss = argb(
        255,
        ((abyss_source >> 16) & 0xff) as f64
            + (FOREST_ABYSS[0] - ((abyss_source >> 16) & 0xff) as f64) * 0.10,
        ((abyss_source >> 8) & 0xff) as f64
            + (FOREST_ABYSS[1] - ((abyss_source >> 8) & 0xff) as f64) * 0.10,
        (abyss_source & 0xff) as f64 + (FOREST_ABYSS[2] - (abyss_source & 0xff) as f64) * 0.10,
    );
    [
        top,
        upper,
        middle,
        lower,
        abyss,
        with_alpha(cool_glow, 0.22),
        with_alpha(cool_glow, 0.0),
        with_alpha(warm_glow, 0.20),
        with_alpha(warm_glow, 0.0),
        with_alpha(ring_tint, 0.16),
        with_alpha(ring_tint, 0.0),
        with_alpha(display_accent, 0.12),
        with_alpha(display_accent, 0.0),
        display_accent,
    ]
}

/// 与 Dart `AerAmbientPaletteExtractor.fromRgba` 对应的纯 Rust 实现。
/// 返回 14 个不透明／带 alpha 的 ARGB32：五段画布、四组双端柔光、一个强调色。
pub fn extract_rgba(rgba: &[u8]) -> Option<[u32; STILL_CORE_PALETTE_COLORS]> {
    if rgba.len() < 4 {
        return None;
    }
    let mut weights = [0.0f64; HUE_BINS];
    let mut sum_r = [0.0f64; HUE_BINS];
    let mut sum_g = [0.0f64; HUE_BINS];
    let mut sum_b = [0.0f64; HUE_BINS];
    let mut alpha_total = 0.0;
    let mut chroma_total = 0.0;
    let mut average_r = 0.0;
    let mut average_g = 0.0;
    let mut average_b = 0.0;

    for pixel in rgba.as_chunks::<4>().0 {
        let alpha = f64::from(pixel[3]) / 255.0;
        if alpha < 0.04 {
            continue;
        }
        let red = f64::from(pixel[0]);
        let green = f64::from(pixel[1]);
        let blue = f64::from(pixel[2]);
        alpha_total += alpha;
        average_r += red * alpha;
        average_g += green * alpha;
        average_b += blue * alpha;
        let maximum = red.max(green).max(blue);
        let minimum = red.min(green).min(blue);
        let delta = maximum - minimum;
        let (hue, saturation) = if delta <= 0.0 || maximum <= 0.0 {
            (0.0, 0.0)
        } else if maximum == red {
            (
                (60.0 * ((green - blue) / delta).rem_euclid(6.0)).rem_euclid(360.0),
                delta / maximum,
            )
        } else if maximum == green {
            (60.0 * ((blue - red) / delta + 2.0), delta / maximum)
        } else {
            (60.0 * ((red - green) / delta + 4.0), delta / maximum)
        };
        let value = maximum / 255.0;
        if saturation < 0.06 || value < 0.05 {
            continue;
        }
        let weight = alpha * saturation * value;
        let bin = (((hue / 360.0) * HUE_BINS as f64).floor() as isize).rem_euclid(HUE_BINS as isize)
            as usize;
        weights[bin] += weight;
        sum_r[bin] += red * weight;
        sum_g[bin] += green * weight;
        sum_b[bin] += blue * weight;
        chroma_total += weight;
    }
    if alpha_total <= 0.0 {
        return None;
    }
    if chroma_total < alpha_total * 0.055 {
        let raw = Hsl::from_rgb(
            round_clamp(average_r / alpha_total),
            round_clamp(average_g / alpha_total),
            round_clamp(average_b / alpha_total),
        );
        return Some(neutral_palette(raw));
    }

    let mut scores = [0.0f64; HUE_BINS];
    for (bin, score) in scores.iter_mut().enumerate() {
        let at =
            |offset: isize| weights[(bin as isize + offset).rem_euclid(HUE_BINS as isize) as usize];
        *score = weights[bin] + (at(-1) + at(1)) * 0.45 + (at(-2) + at(2)) * 0.15;
    }
    let mut selected = Vec::with_capacity(3);
    for pick in 0..3 {
        let mut best_bin = None;
        let mut best_score = 0.0;
        for (bin, &score) in scores.iter().enumerate() {
            if selected
                .iter()
                .any(|&chosen| bin_distance(bin, chosen) <= 2)
            {
                continue;
            }
            if score > best_score {
                best_score = score;
                best_bin = Some(bin);
            }
        }
        let Some(best_bin) = best_bin else { break };
        if pick > 0 && best_score < scores[selected[0]] * 0.085 {
            break;
        }
        selected.push(best_bin);
    }

    let mut seeds = Vec::with_capacity(selected.len());
    for peak in selected {
        let mut weight = 0.0;
        let mut red = 0.0;
        let mut green = 0.0;
        let mut blue = 0.0;
        for offset in [-1isize, 0, 1] {
            let bin = (peak as isize + offset).rem_euclid(HUE_BINS as isize) as usize;
            let bin_weight = weights[bin];
            weight += bin_weight;
            red += sum_r[bin];
            green += sum_g[bin];
            blue += sum_b[bin];
        }
        if weight <= 0.0 {
            continue;
        }
        let hsl = Hsl::from_rgb(
            round_clamp(red / weight),
            round_clamp(green / weight),
            round_clamp(blue / weight),
        );
        seeds.push(HueSeed {
            hue: hsl.hue,
            saturation: hsl.saturation,
            weight,
        });
    }
    if seeds.is_empty() {
        return None;
    }
    seeds.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    let primary = seeds[0];
    let accent = if seeds.len() > 1 && seeds[1].weight >= primary.weight * 0.08 {
        seeds[1]
    } else {
        tonal_companion(primary.hue)
    };
    let discovered_third = seeds
        .iter()
        .skip(2)
        .copied()
        .find(|seed| seed.weight >= primary.weight * 0.10);
    let third = discovered_third.unwrap_or_else(|| intermediate_companion(primary.hue, accent.hue));
    let (cool, warm) = if is_cool_hue(primary.hue) {
        (primary, accent)
    } else if is_cool_hue(accent.hue) {
        (accent, primary)
    } else {
        (primary, accent)
    };
    Some(build_palette(cool, warm, third))
}

/// 新版本化函数：输入由调用方提供的直通 RGBA8，不保留任何指针。
/// `out_words` 必须至少写 14 个 u32 ARGB32。成功返回0，空指针返回-1。
///
/// # Safety
/// 两个指针必须在一个 FFI 调用期间有效，out_words 至少可写 14 个 u32。
#[no_mangle]
pub unsafe extern "C" fn still_core_extract_palette_rgba(
    rgba: *const u8,
    rgba_len: usize,
    out_words: *mut u32,
) -> i32 {
    if rgba.is_null() || out_words.is_null() {
        return crate::STILL_CORE_ERROR_NULL_POINTER;
    }
    if rgba_len < 4 {
        return -2;
    }
    let bytes = std::slice::from_raw_parts(rgba, rgba_len);
    let Some(colors) = extract_rgba(bytes) else {
        return -2;
    };
    std::ptr::copy_nonoverlapping(colors.as_ptr(), out_words, colors.len());
    crate::STILL_CORE_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_palette_matches_dart_color_for_color() {
        let rgba: Vec<u8> = [128, 128, 128, 255].repeat(64);
        assert_eq!(
            extract_rgba(&rgba).unwrap(),
            [
                0xff4c4848, 0xff3f3c3c, 0xff2c2a2a, 0xff1e1d1d, 0xff151414, 0x1cb4b1b1, 0x00b4b1b1,
                0x0fc4c0c0, 0x00c4c0c0, 0x12c4c0c0, 0x00c4c0c0, 0x0dc4c0c0, 0x00c4c0c0, 0xffc4c0c0,
            ]
        );
    }

    #[test]
    fn multi_hue_palette_matches_dart_color_for_color() {
        let colors: [[u8; 4]; 5] = [
            [24, 104, 192, 255],
            [230, 94, 32, 255],
            [80, 170, 90, 255],
            [210, 170, 80, 255],
            [30, 104, 192, 8],
        ];
        let mut rgba = Vec::new();
        for round in 0..24 {
            for index in 0..colors.len() {
                let limit = match index {
                    0 => 16,
                    1 => 7,
                    2 => 4,
                    3 => 2,
                    _ => 8,
                };
                if round < limit {
                    rgba.extend_from_slice(&colors[index]);
                }
            }
        }
        assert_eq!(
            extract_rgba(&rgba).unwrap(),
            [
                0xff395b81, 0xff4e316d, 0xff582848, 0xff412021, 0xff271617, 0x386292c6, 0x006292c6,
                0x33c18362, 0x00c18362, 0x29cfabcf, 0x00cfabcf, 0x1fbdd7a5, 0x00bdd7a5, 0xffbdd7a5,
            ]
        );
    }
}
