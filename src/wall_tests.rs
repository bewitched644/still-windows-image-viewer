use super::*;

fn load_photo_rgba(name: &str) -> (Vec<u8>, usize, usize) {
    let bytes = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets/photos")
            .join(name),
    )
    .expect("read bundled photo");
    let image = image::load_from_memory(&bytes)
        .expect("decode bundled JPEG")
        .to_rgba8();
    let (width, height) = image.dimensions();
    (image.into_raw(), width as usize, height as usize)
}

fn layer_for(name: &str, brightness: f32) -> (WallLayer, WallRecipe) {
    let (rgba, width, height) = load_photo_rgba(name);
    let recipe = prepare_wall_recipe(&rgba, width, height);
    let layer = render_wall_environment(&recipe, brightness);
    (layer, recipe)
}

fn snapshot_mean_luma(layer: &WallLayer) -> f32 {
    let pixels = layer
        .blurred
        .as_bytes(0)
        .expect("cached material snapshot pixels");
    let mut total = 0.0f32;
    let mut count = 0usize;
    for pixel in pixels.as_chunks::<4>().0 {
        assert_eq!(pixel[3], 255, "the material is opaque inside its contour");
        total += (0.2126 * pixel[2] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[0] as f32)
            / 255.0;
        count += 1;
    }
    total / count as f32
}

#[test]
fn only_two_vivid_photo_pixels_are_active_pigments() {
    let mut signatures = std::collections::HashSet::new();
    for name in [
        "ocean.jpg",
        "abstract.jpg",
        "architecture2.jpg",
        "forest.jpg",
        "mountain-lake.jpg",
        "starry-peak.jpg",
    ] {
        let (rgba, _, _) = load_photo_rgba(name);
        let actual_pixels: std::collections::HashSet<[u8; 3]> = rgba
            .chunks_exact(4)
            .map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect();
        let (layer, recipe) = layer_for(name, DEFAULT_WALL_BRIGHTNESS);
        assert_eq!(layer.material_color_count as usize, MATERIAL_COLOR_COUNT);
        for (slot, color) in layer.material_colors.iter().enumerate() {
            if slot == MATERIAL_PRIMARY_SLOT || slot == MATERIAL_SECONDARY_SLOT {
                assert!(color[3] > 0.0, "{name} pigment slot {slot} inactive");
            } else {
                assert_eq!(
                    *color, [0.0; 4],
                    "{name} leaked a third pigment at slot {slot}"
                );
            }
        }

        let primary = recipe.palette.primary;
        let secondary = recipe.palette.secondary;
        assert_ne!(
            primary, secondary,
            "{name} needs distinct primary and secondary"
        );
        for (slot, source) in [
            (MATERIAL_PRIMARY_SLOT, primary),
            (MATERIAL_SECONDARY_SLOT, secondary),
        ] {
            assert!(
                actual_pixels.contains(&source),
                "{name} pigment {source:?} is not a real photo pixel"
            );
            assert!(
                chromatic_pigment(source.map(|channel| channel as f32 / 255.0)),
                "{name} admitted a grey/dusty pigment {source:?}"
            );
            let pigment = layer.material_colors[slot];
            let pigment_level = (0..3)
                .find(|&channel| source[channel] > 0)
                .map(|channel| pigment[channel] * 255.0 / source[channel] as f32)
                .expect("chromatic pigment has a non-zero channel");
            assert!(pigment_level > 0.0 && pigment_level <= MATERIAL_PALETTE_LEVEL + 0.0001);
            for channel in 0..3 {
                let recovered = (pigment[channel] * 255.0 / pigment_level).round() as u8;
                assert_eq!(
                    recovered, source[channel],
                    "{name} slot {slot} changed hue or saturation instead of only fading RGB toward black"
                );
                assert!(pigment[channel] <= source[channel] as f32 / 255.0);
            }
        }
        signatures.insert((primary, secondary));
    }
    assert_eq!(
        signatures.len(),
        6,
        "every photo must yield its own two-pigment signature"
    );
}

#[test]
fn chromatic_gate_rejects_grey_slate_taupe_and_dusty_mauve() {
    for rejected in [
        [128, 128, 128],
        [134, 141, 154], // grey-blue building highlight
        [219, 196, 189], // desaturated warm cream
        [138, 166, 181], // slate sea mist
        [205, 168, 204], // dusty mauve
    ] {
        assert!(
            !chromatic_pigment(rejected.map(|channel| channel as f32 / 255.0)),
            "desaturated {rejected:?} must not become a pigment"
        );
    }
    for accepted in [
        [61, 108, 125],  // ocean teal
        [115, 189, 225], // clear sky blue
        [245, 92, 20],   // saturated orange
        [223, 195, 92],  // forest gold
        [75, 113, 165],  // indigo blue
    ] {
        assert!(
            chromatic_pigment(accepted.map(|channel| channel as f32 / 255.0)),
            "vivid {accepted:?} should remain eligible"
        );
    }

    // Only an actually greyscale image takes the neutral fallback.
    let (width, height) = (48usize, 32usize);
    let mut grey = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let value = (24 + (x * 5 + y * 3).min(180)) as u8;
            grey.extend_from_slice(&[value, value, value, 255]);
        }
    }
    let palette = extract_photo_palette(&grey, width, height);
    assert_eq!(palette.primary[0], palette.primary[1]);
    assert_eq!(palette.primary[1], palette.primary[2]);
    assert_eq!(palette.secondary[0], palette.secondary[1]);
    assert_eq!(palette.secondary[1], palette.secondary[2]);
}

#[test]
fn black_is_the_major_field_and_only_real_pigments_colour_the_rest() {
    let (layer, _) = layer_for("abstract.jpg", DEFAULT_WALL_BRIGHTNESS);
    let pixels = layer.blurred.as_bytes(0).expect("abstract snapshot pixels");
    let mut near_black = 0usize;
    let mut cool = 0usize;
    let mut warm = 0usize;
    let mut total_luma = 0.0f32;
    for pixel in pixels.as_chunks::<4>().0 {
        let red = pixel[2] as f32 / 255.0;
        let green = pixel[1] as f32 / 255.0;
        let blue = pixel[0] as f32 / 255.0;
        let peak = red.max(green).max(blue);
        total_luma += 0.2126 * red + 0.7152 * green + 0.0722 * blue;
        // The dark reserve now carries a small calibrated tint; classify it by
        // its total lightness rather than demanding numerical RGB zero.
        if peak < 0.105 {
            near_black += 1;
        }
        if peak >= 0.12 && blue > red + 0.04 && green > red + 0.015 {
            cool += 1;
        }
        if peak >= 0.12 && red > blue + 0.06 && red > green + 0.04 {
            warm += 1;
        }
    }
    let count = (WALL_TEXTURE_W * WALL_TEXTURE_H) as f32;
    let black_share = near_black as f32 / count;
    let cool_share = cool as f32 / count;
    let warm_share = warm as f32 / count;
    let mean_luma = total_luma / count;
    eprintln!(
        "black_reserve black_share={black_share:.3} cool_share={cool_share:.3} warm_share={warm_share:.3} mean_luma={mean_luma:.4}"
    );
    assert!(
        black_share > 0.50,
        "black must be the major field: {black_share}"
    );
    assert!(mean_luma < 0.14, "wall stays low-key: {mean_luma}");
    assert!(cool_share > 0.015 && warm_share > 0.015);
}

#[test]
fn paper_mesh_trajectories_move_continuously_without_a_wrap_jump() {
    let warm_anchor = material_position(2, 20.0);
    let cool_anchor = material_position(4, 20.0);
    assert!((warm_anchor[0] - 0.31).abs() < 0.02);
    assert!((warm_anchor[1] - 0.88).abs() < 0.02);
    assert!((cool_anchor[0] - 0.79).abs() < 0.02);
    assert!((cool_anchor[1] - 0.33).abs() < 0.02);
    let later = material_position(4, 20.25);
    assert!(
        (later[0] - cool_anchor[0]).abs() + (later[1] - cool_anchor[1]).abs() > 0.04,
        "the Paper trajectory must advance instead of being a static gradient"
    );

    let (layer, _) = layer_for("abstract.jpg", DEFAULT_WALL_BRIGHTNESS);
    let size = [720.0f32, 430.0];
    let mean_difference = |left_time: f32, right_time: f32| {
        let mut sum = 0.0f32;
        let mut count = 0usize;
        for y in 0..43 {
            for x in 0..72 {
                let uv = [(x as f32 + 0.5) / 72.0, (y as f32 + 0.5) / 43.0];
                let left = wall_material_cpu(
                    &layer.material_colors,
                    usize::from(layer.material_color_count),
                    layer.absorber,
                    uv,
                    size,
                    left_time,
                );
                let right = wall_material_cpu(
                    &layer.material_colors,
                    usize::from(layer.material_color_count),
                    layer.absorber,
                    uv,
                    size,
                    right_time,
                );
                sum += (left[0] - right[0]).abs()
                    + (left[1] - right[1]).abs()
                    + (left[2] - right[2]).abs();
                count += 3;
            }
        }
        sum / count as f32
    };
    let continuous = mean_difference(MATERIAL_TIME_ORIGIN, MATERIAL_TIME_ORIGIN + 0.0001);
    let flowing = mean_difference(MATERIAL_TIME_ORIGIN, MATERIAL_TIME_ORIGIN + 1.6);
    eprintln!("flow_delta continuous={continuous:.7} evolved={flowing:.6}");
    assert!(continuous < 0.0001, "flow must be continuous: {continuous}");
    assert!(flowing > 0.0005, "flow must visibly evolve: {flowing}");
    assert!(flowing > continuous * 100.0);
}

#[test]
fn minimal_rail_projects_exhibition_mesh_into_organic_flow_ribbon() {
    for name in ["abstract.jpg", "ocean.jpg", "starry-peak.jpg"] {
        let (layer, _) = layer_for(name, DEFAULT_WALL_BRIGHTNESS);
        let count = usize::from(layer.material_color_count);
        let (width, height) = (240usize, 24usize);
        let mut dark = 0usize;
        let mut vivid = 0usize;
        let mut distinct = std::collections::HashSet::new();
        let mut min_peak = f32::MAX;
        let mut max_chroma = 0.0f32;
        for y in 0..height {
            for x in 0..width {
                let uv = [
                    (x as f32 + 0.5) / width as f32,
                    (y as f32 + 0.5) / height as f32,
                ];
                let color =
                    wall_rail_material_cpu(&layer.material_colors, count, uv, MATERIAL_TIME_ORIGIN);
                let peak = color[0].max(color[1]).max(color[2]);
                let low = color[0].min(color[1]).min(color[2]);
                let chroma = peak - low;
                min_peak = min_peak.min(peak);
                max_chroma = max_chroma.max(chroma);
                if peak < 0.105 {
                    dark += 1;
                }
                if chroma > 0.055 && peak > 0.12 {
                    vivid += 1;
                }
                distinct.insert((
                    (color[0] * 255.0).round() as u8,
                    (color[1] * 255.0).round() as u8,
                    (color[2] * 255.0).round() as u8,
                ));
            }
        }
        let dark_share = dark as f32 / (width * height) as f32;
        eprintln!(
            "rail_paper {name} dark_share={dark_share:.3} vivid_pixels={vivid} distinct={} max_chroma={max_chroma:.3} min_peak={min_peak:.4}",
            distinct.len(),
        );
        assert!(
            dark_share > 0.001,
            "{name} rail lost dark sinks between organic islands: {dark_share}"
        );
        assert!(vivid > 1000, "{name} rail lost organic pigment shapes");
        assert!(max_chroma > 0.10, "{name} rail became monochrome");
        assert!(distinct.len() > 80, "{name} rail is not a flowing mesh");
        assert!(
            min_peak < 0.105,
            "{name} rail lost the black sinks between colour islands: {min_peak}"
        );
    }

    let (layer, _) = layer_for("abstract.jpg", DEFAULT_WALL_BRIGHTNESS);
    let count = usize::from(layer.material_color_count);
    let mean_difference = |left_time: f32, right_time: f32| {
        let mut sum = 0.0f32;
        let mut channels = 0usize;
        for y in 0..12 {
            for x in 0..120 {
                let uv = [(x as f32 + 0.5) / 120.0, (y as f32 + 0.5) / 12.0];
                let left = wall_rail_material_cpu(&layer.material_colors, count, uv, left_time);
                let right = wall_rail_material_cpu(&layer.material_colors, count, uv, right_time);
                for channel in 0..3 {
                    sum += (left[channel] - right[channel]).abs();
                    channels += 1;
                }
            }
        }
        sum / channels as f32
    };
    let continuous = mean_difference(MATERIAL_TIME_ORIGIN, MATERIAL_TIME_ORIGIN + 0.0001);
    let flowing = mean_difference(MATERIAL_TIME_ORIGIN, MATERIAL_TIME_ORIGIN + 1.6);
    // These flow times include the intervals where a single projection has
    // almost no colour. The second phase must keep a real pigment island lit.
    for flow_time in [-0.3f32, 0.1, 0.3, 12.5, 13.0] {
        let mut chroma = 0.0f32;
        for y in 0..4 {
            for x in 0..30 {
                let uv = [(x as f32 + 0.5) / 30.0, (y as f32 + 0.5) / 4.0];
                let color = wall_rail_material_cpu(&layer.material_colors, count, uv, flow_time);
                let high = color[0].max(color[1]).max(color[2]);
                let low = color[0].min(color[1]).min(color[2]);
                chroma += high - low;
            }
        }
        let mean_chroma = chroma / 120.0;
        assert!(
            mean_chroma > 0.03,
            "rail lost colour at flow_time={flow_time}: {mean_chroma}"
        );
    }
    eprintln!("minimal_rail_flow continuous={continuous:.7} evolved={flowing:.6}");
    assert!(continuous < 0.001);
    assert!(flowing > 0.0005);
    assert!(flowing > continuous * 100.0);
    let rail_snapshot = layer.rail_snapshot();
    assert_eq!(
        (
            rail_snapshot.size(0).width.0,
            rail_snapshot.size(0).height.0,
        ),
        (RAIL_TEXTURE_W as i32, RAIL_TEXTURE_H as i32)
    );
}

#[test]
fn gaussian_frost_stays_achromatic_and_paper_grain_is_subtle() {
    let (layer, recipe) = layer_for("abstract.jpg", DEFAULT_WALL_BRIGHTNESS);
    let frost_luma = luma(recipe.frosted_overall);
    assert!(
        (0.15..0.70).contains(&frost_luma),
        "frosted mean {frost_luma}"
    );
    let expected_absorber = material_absorber(recipe.palette.dominant, 1.0);
    for channel in 0..3 {
        assert!((layer.absorber[channel] - expected_absorber[channel]).abs() < 0.00001);
    }
    assert!(
        layer.absorber.iter().copied().fold(0.0f32, f32::max) > 0.0,
        "the dark reserve must receive a little of the dominant photo colour"
    );
    assert_eq!(
        (
            layer.blurred.size(0).width.0,
            layer.blurred.size(0).height.0
        ),
        (WALL_TEXTURE_W as i32, WALL_TEXTURE_H as i32)
    );
    let mean = snapshot_mean_luma(&layer);
    assert!((0.040..0.145).contains(&mean), "snapshot mean luma {mean}");

    let pixels = layer.blurred.as_bytes(0).expect("snapshot pixels");
    let sample_luma = |x: usize, y: usize| {
        let index = (y * WALL_TEXTURE_W + x) * 4;
        (0.2126 * pixels[index + 2] as f32
            + 0.7152 * pixels[index + 1] as f32
            + 0.0722 * pixels[index] as f32)
            / 255.0
    };
    let mut adjacent_difference = 0.0f32;
    let mut samples = 0usize;
    for y in 40..240 {
        for x in 80..400 {
            adjacent_difference += (sample_luma(x, y) - sample_luma(x + 1, y)).abs();
            samples += 1;
        }
    }
    let grain = adjacent_difference / samples as f32;
    eprintln!("paper_grain adjacent_delta={grain:.6}");
    assert!(
        grain > 0.00012,
        "paper grain disappeared: adjacent delta {grain}"
    );
    assert!(MATERIAL_GRAIN_OVERLAY <= 0.032 && MATERIAL_GRAIN_MIXER <= 0.055);
}

#[test]
fn brightness_fades_real_pigments_and_presentation_receives_exact_palette() {
    let (rgba, _, _) = load_photo_rgba("abstract.jpg");
    let recipe = prepare_wall_recipe(&rgba, 96, 64);
    let deep = render_wall_environment(&recipe, 0.28);
    let lifted = render_wall_environment(&recipe, 0.78);
    let deep_mean = snapshot_mean_luma(&deep);
    let lifted_mean = snapshot_mean_luma(&lifted);
    eprintln!("brightness deep={deep_mean:.4} lifted={lifted_mean:.4}");
    assert!(lifted_mean > deep_mean + 0.012);
    assert!(
        lifted_mean < 0.16,
        "even lifted wall stays low-key: {lifted_mean}"
    );
    assert!(deep.absorber.iter().all(|channel| *channel > 0.0));
    assert!(lifted.absorber.iter().all(|channel| *channel > 0.0));
    for channel in 0..3 {
        assert!(lifted.absorber[channel] > deep.absorber[channel]);
        assert!(
            (lifted.absorber[channel] / deep.absorber[channel] - 0.78f32 / 0.28f32).abs() < 0.001
        );
    }
    for (index, color) in lifted
        .material_colors
        .iter()
        .take(MATERIAL_COLOR_COUNT)
        .enumerate()
    {
        if index == MATERIAL_PRIMARY_SLOT || index == MATERIAL_SECONDARY_SLOT {
            assert!(color[0].max(color[1]).max(color[2]) <= 0.80);
        }
    }

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/photos/abstract.jpg");
    let (_, decoded, decoded_recipe) =
        decode_photo(&path, 882, 588, Some(0.78)).expect("decoded wall");
    let decoded = decoded.expect("decoded layer");
    let direct = render_wall_environment(&decoded_recipe.expect("recipe"), 0.78);
    assert_eq!(
        decoded.blurred.as_bytes(0).expect("decoded pixels"),
        direct.blurred.as_bytes(0).expect("direct pixels")
    );

    let bounds = [0.0, 0.0, 1506.0, 900.0];
    let material = direct.presentation_material(Some(&deep), 0.6, 0.35, bounds);
    assert_eq!(material.color_count as usize, MATERIAL_COLOR_COUNT);
    assert_eq!(material.previous_color_count as usize, MATERIAL_COLOR_COUNT);
    assert_eq!(material.colors, direct.material_colors);
    assert_eq!(material.previous_colors, deep.material_colors);
    assert_eq!(material.bounds, bounds);
    assert_eq!(material.transition, 0.35);
    assert_eq!(material.time, 0.6);
    assert_eq!(material.distortion, MATERIAL_DISTORTION);
    assert_eq!(material.swirl, MATERIAL_SWIRL);
    assert_eq!(material.grain_mixer, MATERIAL_GRAIN_MIXER);
    assert_eq!(material.grain_overlay, MATERIAL_GRAIN_OVERLAY);
    assert_eq!(material.vignette, MATERIAL_VIGNETTE);
    assert_eq!(material.saturation, DEFAULT_WALL_SATURATION);
    assert_eq!(material.glass, DEFAULT_WALL_GLASS);
    assert_eq!(
        material.absorber,
        [
            direct.absorber[0],
            direct.absorber[1],
            direct.absorber[2],
            0.0,
        ]
    );
}

#[test]
fn wall_material_tuning_changes_saturation_and_glass_independently() {
    let (layer, _) = layer_for("abstract.jpg", DEFAULT_WALL_BRIGHTNESS);
    let count = usize::from(layer.material_color_count);
    let uv = [0.12, 0.08];
    let size = [1506.0f32, 900.0];
    let render = |saturation: f32, glass: f32| {
        wall_material_tuned_cpu(
            &layer.material_colors,
            count,
            layer.absorber,
            uv,
            size,
            MATERIAL_TIME_ORIGIN,
            saturation,
            glass,
        )
    };
    let chroma = |color: [f32; 3]| {
        color[0].max(color[1]).max(color[2]) - color[0].min(color[1]).min(color[2])
    };
    let base = render(1.0, 1.0);
    let bare = render(1.0, 0.0);
    let neutral = render(0.0, 0.0);
    let vivid = render(1.5, 0.0);
    assert!(chroma(bare) > 0.01);
    assert!(chroma(neutral) < 0.00001, "zero saturation must be neutral");
    assert!(
        chroma(vivid) > chroma(bare) * 1.20,
        "boost deepens sampled chroma"
    );

    let stronger = render(1.0, 1.4);
    let delta = |left: [f32; 3], right: [f32; 3]| {
        (0..3)
            .map(|channel| (left[channel] - right[channel]).abs())
            .sum::<f32>()
    };
    assert!(
        delta(base, bare) > 0.02,
        "glass strength must affect finish"
    );
    assert!(
        delta(stronger, base) > 0.02,
        "glass can be softened or strengthened"
    );

    let rail = |glass: f32| {
        wall_rail_material_tuned_cpu(
            &layer.material_colors,
            count,
            [0.075, 0.062],
            MATERIAL_TIME_ORIGIN,
            1.0,
            glass,
        )
    };
    assert!(delta(rail(1.0), rail(0.0)).is_finite());
    assert!(delta(rail(1.0), rail(0.0)) > 0.01);

    let default_noise = wall_noise_gain(DEFAULT_WALL_NOISE);
    assert_eq!(default_noise, 1.0);
    assert_eq!(wall_noise_gain(0.0), 0.0);
    assert!(wall_noise_gain(0.64) > default_noise * 1.99);
    assert_eq!(wall_noise_gain(f32::NAN), 1.0);
}

#[test]
fn thumbnail_saturation_matrix_matches_flutter_reference() {
    let mut source_rgba = vec![100, 100, 100, 255].repeat(142 * 96);
    let red_index = (48 * 142 + 70) * 4;
    source_rgba[red_index..red_index + 4].copy_from_slice(&[255, 0, 0, 255]);
    let source = render_image_from_rgba(142, 96, source_rgba);
    let output = thumbnail_display_image(&source);
    assert_eq!(output.size(0).width.0, 142);
    assert_eq!(output.size(0).height.0, 96);
    let pixels = output.as_bytes(0).expect("BGRA thumbnail");
    assert_eq!(pixels[3], 0, "baked rounded mask clears the corner");
    assert_eq!(
        &pixels[red_index..red_index + 4],
        &[7, 7, 231, 255],
        "red uses original matrix"
    );
    // The source B row sums to 1.10, so even neutral blue rises to 110.
    assert_eq!(
        &pixels[red_index + 4..red_index + 8],
        &[110, 100, 100, 255],
        "blue row matches source"
    );
}

fn banded_thumbnail_source(width: usize, height: usize, vertical: bool) -> Arc<RenderImage> {
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let band = if vertical {
                x * 3 / width
            } else {
                y * 3 / height
            };
            let colour = match band {
                0 => [255, 0, 0, 255],
                1 => [0, 200, 0, 255],
                _ => [0, 0, 255, 255],
            };
            rgba.extend_from_slice(&colour);
        }
    }
    render_image_from_rgba(width, height, rgba)
}

fn assert_canonical_rounded_mask(output: &Arc<RenderImage>) {
    let size = output.size(0);
    assert_eq!((size.width.0, size.height.0), (142, 96));
    let pixels = output.as_bytes(0).expect("canonical BGRA thumbnail");
    for (x, y) in [(0, 0), (141, 0), (0, 95), (141, 95)] {
        assert_eq!(
            pixels[(y * 142 + x) * 4 + 3],
            0,
            "corner ({x},{y}) must be transparent"
        );
    }
    let centre_alpha = pixels[(48 * 142 + 71) * 4 + 3];
    assert_eq!(centre_alpha, 255, "opaque interior keeps full alpha");
}

#[test]
fn portrait_thumbnail_centre_crops_before_baking_round_corners() {
    // 80×160 portrait: cover scaling shows only a centred vertical slice of
    // the green middle band. The top red and bottom blue bands must not be
    // squeezed into the 71×48 frame.
    let output = thumbnail_display_image(&banded_thumbnail_source(80, 160, false));
    assert_canonical_rounded_mask(&output);
    let pixels = output.as_bytes(0).expect("portrait thumbnail");
    let centre = (48 * 142 + 71) * 4;
    let (blue, green, red) = (pixels[centre], pixels[centre + 1], pixels[centre + 2]);
    assert!(
        green > 150 && red < 40 && blue < 40,
        "expected middle green band, got BGRA=({blue},{green},{red})"
    );
}

#[test]
fn ultrawide_thumbnail_centre_crops_before_baking_round_corners() {
    // 210×90 is 21:9. Cover scaling fills 142×96 and crops equal widths from
    // both sides; the three source bands remain in their correct horizontal
    // order while all four baked corners now belong to the visible frame.
    let output = thumbnail_display_image(&banded_thumbnail_source(210, 90, true));
    assert_canonical_rounded_mask(&output);
    let pixels = output.as_bytes(0).expect("ultrawide thumbnail");
    let pixel = |x: usize| {
        let index = (48 * 142 + x) * 4;
        (pixels[index], pixels[index + 1], pixels[index + 2])
    };
    let left = pixel(12);
    let centre = pixel(71);
    let right = pixel(129);
    assert!(
        left.2 > 180 && left.1 < 40,
        "left sample stays red: {left:?}"
    );
    assert!(
        centre.1 > 150 && centre.0 < 40,
        "centre sample stays green: {centre:?}"
    );
    assert!(
        right.0 > 180 && right.1 < 40,
        "right sample stays blue: {right:?}"
    );
}

fn salient_thumbnail_source(
    width: usize,
    height: usize,
    subject: (usize, usize, usize, usize),
) -> Arc<RenderImage> {
    let mut rgba = Vec::with_capacity(width * height * 4);
    let (left, top, right, bottom) = subject;
    for y in 0..height {
        for x in 0..width {
            if (left..right).contains(&x) && (top..bottom).contains(&y) {
                // Warm face-like colour; the background is quiet navy.
                rgba.extend_from_slice(&[235, 155, 105, 255]);
            } else {
                rgba.extend_from_slice(&[18, 30, 54, 255]);
            }
        }
    }
    render_image_from_rgba(width, height, rgba)
}

fn bgra_pixel(image: &Arc<RenderImage>, x: usize, y: usize) -> (u8, u8, u8, u8) {
    let bytes = image.as_bytes(0).expect("BGRA thumbnail pixels");
    let index = (y * 142 + x) * 4;
    (
        bytes[index],
        bytes[index + 1],
        bytes[index + 2],
        bytes[index + 3],
    )
}

#[test]
fn subject_aware_crop_recovers_an_off_centre_landscape_subject() {
    // A 2:1 source only shows the middle 177.5px in the 71:48 texture.
    // A warm, high-contrast subject placed at the far right is completely
    // outside that centre crop and must be recovered by the attention vote.
    let source = salient_thumbnail_source(240, 120, (212, 30, 238, 92));
    let centred = thumbnail_display_image_with_crop(&source, false);
    let aware = thumbnail_display_image_with_crop(&source, true);
    assert_canonical_rounded_mask(&centred);
    assert_canonical_rounded_mask(&aware);
    let centred_right = bgra_pixel(&centred, 132, 48);
    let aware_right = bgra_pixel(&aware, 132, 48);
    assert!(
        centred_right.2 < 80,
        "the historical centre crop sees only dark background here: {centred_right:?}"
    );
    assert!(
        aware_right.2 > 180 && aware_right.2 > aware_right.0 + 60,
        "subject-aware crop should retain the warm right-hand subject: {aware_right:?}"
    );
    assert_ne!(
        centred.as_bytes(0).expect("centre pixels"),
        aware.as_bytes(0).expect("aware pixels"),
        "the setting must change real thumbnail pixels"
    );
}

#[test]
fn subject_aware_crop_recovers_a_high_portrait_subject() {
    // 1:2 source: cover only keeps 67.6px of the 200px height. The centre
    // window starts below the face-like subject near the top.
    let source = salient_thumbnail_source(100, 200, (32, 6, 68, 30));
    let centred = thumbnail_display_image_with_crop(&source, false);
    let aware = thumbnail_display_image_with_crop(&source, true);
    assert_canonical_rounded_mask(&aware);
    let centred_top = bgra_pixel(&centred, 71, 13);
    let aware_top = bgra_pixel(&aware, 71, 13);
    assert!(
        centred_top.2 < 80,
        "centre window misses top subject: {centred_top:?}"
    );
    assert!(
        aware_top.2 > 180 && aware_top.2 > aware_top.0 + 60,
        "portrait attention crop should move toward the top subject: {aware_top:?}"
    );
}

#[test]
fn subject_aware_crop_falls_back_to_exact_centre_for_flat_sources() {
    let mut rgba = Vec::with_capacity(240 * 120 * 4);
    for _ in 0..240 * 120 {
        rgba.extend_from_slice(&[18, 30, 54, 255]);
    }
    let source = render_image_from_rgba(240, 120, rgba);
    let centred = thumbnail_display_image(&source);
    let aware = thumbnail_display_image_with_crop(&source, true);
    assert_eq!(
        centred.as_bytes(0).expect("centre pixels"),
        aware.as_bytes(0).expect("fallback pixels"),
        "a flat image has no saliency evidence and must keep the exact centre crop"
    );
}

#[test]
fn startup_file_argument_keeps_unicode_spaces_and_relative_paths_native() {
    let absolute = PathBuf::from(r"H:\看图软件\未标题-1.psd");
    let parsed = startup_path_from_args([
        OsString::from(r"H:\看图软件\app_gpui\target\release\still.exe"),
        OsString::from("--unrelated-switch"),
        absolute.as_os_str().to_owned(),
    ]);
    assert_eq!(parsed, Some(absolute));

    let relative = startup_path_from_args([
        OsString::from("still.exe"),
        OsString::from("带 空格 的图片.psd"),
    ])
    .expect("relative path");
    assert!(relative.is_absolute());
    assert!(relative.ends_with("带 空格 的图片.psd"));
    assert_eq!(startup_path_from_args([OsString::from("still.exe")]), None);
}
