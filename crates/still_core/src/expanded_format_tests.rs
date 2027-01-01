use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::image_info::{
    probe_bytes, probe_path, FORMAT_AVIF, FORMAT_HEIF, FORMAT_JPEG2000, FORMAT_JXL, FORMAT_OPENEXR,
    FORMAT_PSD, FORMAT_RADIANCE_HDR, FORMAT_RAW, FORMAT_SVG,
};
use crate::raster::{
    render_fit_rgba_controlled, render_fit_rgba_encoded_controlled, render_hdr_preview_rgba16,
    StillCoreRenderLimits, STILL_CORE_ERROR_CANCELLED, STILL_CORE_ERROR_DECODE_FAILED,
    STILL_CORE_ERROR_PIXEL_LIMIT,
};

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

const FIXTURES: [(&str, u32); 8] = [
    ("red.avif", FORMAT_AVIF),
    ("orange.heic", FORMAT_HEIF),
    ("gradient_mesh.jxl", FORMAT_JXL),
    ("sample.psd", FORMAT_PSD),
    ("shapes_and_text.svg", FORMAT_SVG),
    ("synthetic.dng", FORMAT_RAW),
    ("sample.jp2", FORMAT_JPEG2000),
    ("sample.j2k", FORMAT_JPEG2000),
];

#[test]
fn expanded_formats_probe_decode_and_resize() {
    for (name, expected_format) in FIXTURES {
        let path = fixture(name);
        let info = probe_path(&path).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let bytes = std::fs::read(&path).unwrap();
        let by_bytes =
            probe_bytes(&bytes).unwrap_or_else(|error| panic!("{name} bytes: {error:?}"));
        assert_eq!(
            (info.format, info.width, info.height),
            (expected_format, by_bytes.width, by_bytes.height),
            "{name}"
        );
        assert_eq!(by_bytes, info, "{name}: path and byte probes disagree");

        let fitted =
            render_fit_rgba_controlled(&path, 96, 96, StillCoreRenderLimits::default(), None)
                .unwrap_or_else(|code| panic!("{name}: render failed {code}"));
        assert!(fitted.width > 0 && fitted.height > 0);
        assert!(fitted.width <= 96 && fitted.height <= 96);
        assert_eq!(
            fitted.pixels.len(),
            fitted.width as usize * fitted.height as usize * 4
        );
        assert!(
            fitted.width == 96 || fitted.height == 96,
            "{name}: fit did not fill one target axis"
        );
        let visible = fitted
            .pixels
            .chunks_exact(4)
            .filter(|pixel| pixel[3] > 0 && pixel[..3].iter().any(|&v| v > 2))
            .count();
        assert!(visible > 0, "{name}: decoded raster is empty");
        eprintln!(
            "{name}: format={} source={}x{} depth={} alpha={} frames={} fitted={}x{} visible={visible}",
            info.format,
            info.width,
            info.height,
            info.bits_per_channel,
            info.flags & crate::IMAGE_FLAG_HAS_ALPHA != 0,
            info.frame_count,
            fitted.width,
            fitted.height,
        );
    }
}

#[test]
fn expanded_formats_honor_cancel_and_decoded_budget() {
    let cancelled = Arc::new(AtomicBool::new(true));
    let tight = StillCoreRenderLimits {
        max_compressed_bytes: 512 * 1024 * 1024,
        max_decoded_bytes: 64,
        max_output_bytes: 1024,
    };
    for (name, _) in FIXTURES {
        let path = fixture(name);
        let cancelled_code = render_fit_rgba_controlled(
            &path,
            96,
            96,
            StillCoreRenderLimits::default(),
            Some(&cancelled),
        )
        .err()
        .unwrap_or_else(|| panic!("{name}: cancellation returned an image"));
        assert_eq!(
            cancelled_code, STILL_CORE_ERROR_CANCELLED,
            "{name}: cancellation"
        );
        let budget_code = render_fit_rgba_controlled(&path, 96, 96, tight, None)
            .err()
            .unwrap_or_else(|| panic!("{name}: tiny budget returned an image"));
        assert_eq!(
            budget_code, STILL_CORE_ERROR_PIXEL_LIMIT,
            "{name}: decoded budget"
        );
    }
}

#[test]
fn heic_container_irot_is_applied_once() {
    let path = fixture("rotated.heic");
    let info = probe_path(&path).expect("rotated HEIC probe");
    assert_eq!(info.format, FORMAT_HEIF);
    assert_eq!((info.width, info.height, info.orientation), (200, 300, 1));

    let rendered =
        render_fit_rgba_controlled(&path, 200, 300, StillCoreRenderLimits::default(), None)
            .expect("rotated HEIC render");
    assert_eq!((rendered.width, rendered.height), (200, 300));
    let pixel = |x: usize, y: usize| {
        let offset = (y * 200 + x) * 4;
        [
            rendered.pixels[offset],
            rendered.pixels[offset + 1],
            rendered.pixels[offset + 2],
            rendered.pixels[offset + 3],
        ]
    };
    let top_right_red = pixel(180, 30);
    let bottom_right_blue = pixel(180, 270);
    assert!(
        top_right_red[0] > 180 && top_right_red[1] < 45 && top_right_red[2] < 45,
        "{top_right_red:?}"
    );
    assert!(
        bottom_right_blue[2] > 180 && bottom_right_blue[0] < 45 && bottom_right_blue[1] < 45,
        "{bottom_right_blue:?}"
    );
    assert_eq!(top_right_red[3], 255);
    assert_eq!(bottom_right_blue[3], 255);
}

#[test]
fn radiance_hdr_decodes_to_float_and_tone_maps_highlights_before_display() {
    let pixels = [
        image::Rgb([0.25, 0.1, 0.05]),
        image::Rgb([4.0, 2.0, 1.0]),
        image::Rgb([2.0, 1.5, 1.0]),
        image::Rgb([0.05, 0.1, 0.25]),
    ];
    let mut encoded = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut encoded)
        .encode(&pixels, 4, 1)
        .unwrap();
    let info = probe_bytes(&encoded).expect("Radiance RGBE probe");
    assert_eq!(info.format, FORMAT_RADIANCE_HDR);
    assert_eq!((info.width, info.height, info.bits_per_channel), (4, 1, 32));
    let rendered = render_fit_rgba_encoded_controlled(
        &encoded,
        info,
        4,
        1,
        StillCoreRenderLimits::default(),
        None,
    )
    .expect("Radiance RGBE render");
    assert_eq!((rendered.width, rendered.height), (4, 1));

    let pixel = |x: usize| &rendered.pixels[x * 4..x * 4 + 4];
    // 0.25／0.10／0.05 线性光在白点以下保持层次；RGBE 的 8 位尾数允许 1–2 级舍入差。
    for (actual, expected) in pixel(0)[..3].iter().zip([137u8, 89, 63]) {
        assert!((*actual).abs_diff(expected) <= 2, "{actual} vs {expected}");
    }
    // 4.0 高光占满 SDR 白点；2.0 次高光必须落在白点以下，而非一起被截成 255。
    assert!(pixel(1)[0] >= 250);
    assert!((180..=195).contains(&pixel(1)[1]), "{:?}", pixel(1));
    assert!((130..=142).contains(&pixel(1)[2]), "{:?}", pixel(1));
    assert!((238..=252).contains(&pixel(2)[0]), "{:?}", pixel(2));
    assert_eq!(pixel(0)[3], 255);

    let tight = StillCoreRenderLimits {
        max_compressed_bytes: encoded.len() as u64,
        max_decoded_bytes: 8,
        max_output_bytes: 1024,
    };
    assert_eq!(
        render_fit_rgba_encoded_controlled(&encoded, info, 4, 1, tight, None).err(),
        Some(STILL_CORE_ERROR_PIXEL_LIMIT)
    );
}

#[test]
fn openexr_decodes_rgba_float_and_preserves_alpha_after_tone_mapping() {
    use image::ImageEncoder;

    let floats = [
        0.25f32, 0.1, 0.05, 1.0, // 白点以下的普通线性光
        4.0, 2.0, 1.0, 1.0, // SDR 白点以外的高光
        2.0, 1.5, 1.0, 0.5, // 次高光与半透明 alpha
    ];
    let mut raw = Vec::with_capacity(floats.len() * 4);
    for value in floats {
        raw.extend_from_slice(&value.to_ne_bytes());
    }
    let mut cursor = std::io::Cursor::new(Vec::new());
    image::codecs::openexr::OpenExrEncoder::new(&mut cursor)
        .write_image(&raw, 3, 1, image::ExtendedColorType::Rgba32F)
        .unwrap();
    let encoded = cursor.into_inner();
    let info = probe_bytes(&encoded).expect("OpenEXR probe");
    assert_eq!(info.format, FORMAT_OPENEXR);
    assert_eq!((info.width, info.height, info.bits_per_channel), (3, 1, 32));
    assert_ne!(info.flags & crate::IMAGE_FLAG_HAS_ALPHA, 0);
    let rendered = render_fit_rgba_encoded_controlled(
        &encoded,
        info,
        3,
        1,
        StillCoreRenderLimits::default(),
        None,
    )
    .expect("OpenEXR render");
    assert_eq!((rendered.width, rendered.height), (3, 1));
    let pixel = |x: usize| &rendered.pixels[x * 4..x * 4 + 4];
    assert_eq!(pixel(0), &[137, 89, 63, 255]);
    assert_eq!(pixel(1), &[255, 188, 137, 255]);
    assert!((238..=252).contains(&pixel(2)[0]), "{:?}", pixel(2));
    assert!(pixel(2)[0] > pixel(2)[1] && pixel(2)[1] > pixel(2)[2]);
    assert_eq!(pixel(2)[3], 128);

    let path = std::env::temp_dir().join(format!("still-native-hdr-{}.exr", std::process::id()));
    std::fs::write(&path, &encoded).unwrap();
    let native = render_hdr_preview_rgba16(path.to_str().unwrap(), 4.0).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!((native.width, native.height), (3, 1));
    assert_eq!(native.rgba16f.len(), 12);
    let red_peak = half::f16::from_bits(native.rgba16f[4]).to_f32();
    let green_peak = half::f16::from_bits(native.rgba16f[5]).to_f32();
    assert!((red_peak - 4.0).abs() < 0.02, "{red_peak}");
    assert!(green_peak > 1.0 && green_peak < red_peak);
    assert_eq!(half::f16::from_bits(native.rgba16f[3]).to_f32(), 1.0);
}

#[test]
#[ignore = "manual validation against the real Apple HDR gain-map HEIC in 测试素材"]
fn real_apple_hdr_gain_map_is_fused_before_sdr_tone_mapping() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../测试素材/苹果实况照片/Apple iPhone 15/Apple-iPhone15-LivePhoto.HEIC")
        .to_string_lossy()
        .into_owned();
    let bytes = std::fs::read(&path).expect("local Apple HEIC fixture");
    let options = heifer::Options::new();
    let gain = heifer::read_gain_map_with_options(&bytes, &options)
        .expect("gain-map metadata")
        .expect("Apple HDR gain map");
    assert!(gain.headroom > 1.0);
    let hdr = heifer::decode_hdr_with_options(&bytes, &options, f32::INFINITY)
        .expect("HDR intent decodes");
    assert!(hdr.headroom > 1.0);
    let bright = hdr
        .data
        .chunks_exact(3)
        .filter(|pixel| pixel.iter().copied().fold(0.0f32, f32::max) > 1.0)
        .count();
    assert!(
        bright > 1_000_000,
        "HDR highlights were not restored: {bright}"
    );

    let info = probe_path(&path).expect("STILL HEIC probe");
    assert_eq!(info.format, FORMAT_HEIF);
    assert_eq!((info.width, info.height), (hdr.width, hdr.height));
    let rendered =
        render_fit_rgba_controlled(&path, 1200, 800, StillCoreRenderLimits::default(), None)
            .expect("STILL renders gain-mapped Apple HEIC");
    assert_eq!((rendered.width, rendered.height), (600, 800));
    assert!(
        rendered
            .pixels
            .chunks_exact(4)
            .filter(|pixel| pixel[..3].iter().any(|&value| value > 4))
            .count()
            > 400_000
    );
}

fn push_psd_u16(output: &mut Vec<u8>, value: u16) {
    output.extend_from_slice(&value.to_be_bytes());
}

fn push_psd_u32(output: &mut Vec<u8>, value: u32) {
    output.extend_from_slice(&value.to_be_bytes());
}

/// 3 通道、8 位 RGB 合成 PSD。`resources` 模拟真实 Photoshop 文件中
/// 远大于像素区的资源／图层元数据，解码器必须跳过它而不是全量解析。
fn synthetic_rgb_psd(compression: u16, resources: usize) -> (Vec<u8>, Vec<u8>) {
    const WIDTH: usize = 5;
    const HEIGHT: usize = 4;
    let pixels = WIDTH * HEIGHT;
    let mut planes = [vec![0u8; pixels], vec![0u8; pixels], vec![0u8; pixels]];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let index = y * WIDTH + x;
            planes[0][index] = (index * 7 + 3) as u8;
            planes[1][index] = (index * 5 + 17) as u8;
            planes[2][index] = (index * 11 + 29) as u8;
        }
    }
    let mut expected = Vec::with_capacity(pixels * 4);
    for index in 0..pixels {
        expected.extend_from_slice(&[planes[0][index], planes[1][index], planes[2][index], 255]);
    }

    let mut psd = b"8BPS".to_vec();
    push_psd_u16(&mut psd, 1);
    psd.extend_from_slice(&[0; 6]);
    push_psd_u16(&mut psd, 3);
    push_psd_u32(&mut psd, HEIGHT as u32);
    push_psd_u32(&mut psd, WIDTH as u32);
    push_psd_u16(&mut psd, 8);
    push_psd_u16(&mut psd, 3);
    push_psd_u32(&mut psd, 0);
    push_psd_u32(&mut psd, resources as u32);
    psd.resize(psd.len() + resources, 0xEE);
    push_psd_u32(&mut psd, 0);
    push_psd_u16(&mut psd, compression);
    if compression == 0 {
        for plane in &planes {
            psd.extend_from_slice(plane);
        }
    } else if compression == 1 {
        let row_count = 1 + WIDTH;
        for _channel in 0..3 {
            for _row in 0..HEIGHT {
                push_psd_u16(&mut psd, row_count as u16);
            }
        }
        for plane in &planes {
            for row in plane.as_chunks::<WIDTH>().0 {
                psd.push((WIDTH - 1) as u8);
                psd.extend_from_slice(row);
            }
        }
    }
    (psd, expected)
}

#[test]
fn psd_rgb8_raw_and_rle_skip_large_metadata_and_keep_pixels() {
    for (compression, resources) in [(0, 32 * 1024), (1, 128 * 1024)] {
        let (psd, expected) = synthetic_rgb_psd(compression, resources);
        let info = probe_bytes(&psd).expect("synthetic RGB PSD probe");
        assert_eq!(info.format, FORMAT_PSD);
        assert_eq!((info.width, info.height, info.bits_per_channel), (5, 4, 8));
        let rendered = render_fit_rgba_encoded_controlled(
            &psd,
            info,
            5,
            4,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap_or_else(|code| panic!("PSD compression {compression} failed: {code}"));
        assert_eq!((rendered.width, rendered.height), (5, 4));
        assert_eq!(rendered.pixels, expected, "compression {compression}");
    }

    let (unsupported_zip, _) = synthetic_rgb_psd(2, 0);
    let info = probe_bytes(&unsupported_zip).expect("header still probes");
    let error = render_fit_rgba_encoded_controlled(
        &unsupported_zip,
        info,
        5,
        4,
        StillCoreRenderLimits::default(),
        None,
    )
    .err()
    .expect("unsupported ZIP compression must return an error");
    assert_eq!(error, STILL_CORE_ERROR_DECODE_FAILED);
}

#[test]
fn jpeg2000_jp2_container_and_raw_j2k_codestream_match() {
    let jp2 = render_fit_rgba_controlled(
        &fixture("sample.jp2"),
        256,
        256,
        StillCoreRenderLimits::default(),
        None,
    )
    .expect("JP2 container decode");
    let j2k = render_fit_rgba_controlled(
        &fixture("sample.j2k"),
        256,
        256,
        StillCoreRenderLimits::default(),
        None,
    )
    .expect("raw J2K codestream decode");
    assert_eq!((jp2.width, jp2.height), (256, 256));
    assert_eq!((j2k.width, j2k.height), (256, 256));
    assert_eq!(jp2.pixels, j2k.pixels);
    assert!(jp2
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] < 255));
}
