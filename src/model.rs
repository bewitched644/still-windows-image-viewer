//! Product facts used by the first GPUI migration slice. These mirror the
//! built-in records of the archived Flutter source (`旧方案/app_still/lib/data/demo_photos.dart`);
//! decoded pixels and presentation remain owned by `still_core` and GPUI respectively.

use crate::i18n::{tfmt, tr};
use std::borrow::Cow;
use std::ffi::CString;
use std::path::Path;

use still_core::{
    FORMAT_AVIF, FORMAT_BMP, FORMAT_GIF, FORMAT_HEIF, FORMAT_JPEG, FORMAT_JPEG2000, FORMAT_JXL,
    FORMAT_OPENEXR, FORMAT_PNG, FORMAT_PSD, FORMAT_QOI, FORMAT_RADIANCE_HDR, FORMAT_RAW,
    FORMAT_SVG, FORMAT_TIFF, FORMAT_WEBP, IMAGE_FLAG_HAS_ALPHA, StillCoreImageInfo,
    still_core_probe_path,
};

#[derive(Clone, Debug)]
pub struct PhotoSpec {
    pub file: Cow<'static, str>,
    pub title: Cow<'static, str>,
    pub badge: Cow<'static, str>,
    pub location: Cow<'static, str>,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub format: Cow<'static, str>,
    pub bits_per_channel: u32,
    pub has_alpha: bool,
    pub frames: u32,
}

/// Fixed editorial copy for the bottom-left dock ornament. It deliberately
/// never derives from a file name, stem or title, so arbitrarily long local
/// names cannot leak into (or overflow) the minimal and exhibition docks.
pub const DOCK_EPIGRAPH: &str = "此刻，静帧。";
pub const DOCK_EPIGRAPH_META: &str = "STILL · LIGHT & SHADOW";

/// 照片标题：内置照片的标题是中文词条键，随界面语言翻译；本地／导入照片的标题原样显示。
pub(crate) fn photo_title(spec: &PhotoSpec) -> &str {
    match &spec.title {
        Cow::Borrowed(zh) => tr(zh),
        Cow::Owned(title) => title.as_str(),
    }
}

pub const PHOTOS: [PhotoSpec; 6] = [
    PhotoSpec {
        file: Cow::Borrowed("ocean.jpg"),
        title: Cow::Borrowed("静水。"),
        badge: Cow::Borrowed("SALT AIR · MORNING STUDY"),
        location: Cow::Borrowed("OSTEND · 07:14 AM"),
        width: 2400,
        height: 1600,
        bytes: 478_530,
        format: Cow::Borrowed("JPEG"),
        bits_per_channel: 8,
        has_alpha: false,
        frames: 1,
    },
    PhotoSpec {
        file: Cow::Borrowed("architecture2.jpg"),
        title: Cow::Borrowed("蓝调时刻。"),
        badge: Cow::Borrowed("OPEN SKY · FORM STUDY"),
        location: Cow::Borrowed("COPENHAGEN · 12:26 PM"),
        width: 2400,
        height: 3062,
        bytes: 877_869,
        format: Cow::Borrowed("JPEG"),
        bits_per_channel: 8,
        has_alpha: false,
        frames: 1,
    },
    PhotoSpec {
        file: Cow::Borrowed("forest.jpg"),
        title: Cow::Borrowed("林间静谧。"),
        badge: Cow::Borrowed("DEEP WOODS · SLOW MORNING"),
        location: Cow::Borrowed("BLACK FOREST · 08:03 AM"),
        width: 2400,
        height: 1598,
        bytes: 1_191_870,
        format: Cow::Borrowed("JPEG"),
        bits_per_channel: 8,
        has_alpha: false,
        frames: 1,
    },
    PhotoSpec {
        file: Cow::Borrowed("mountain-lake.jpg"),
        title: Cow::Borrowed("湖面如镜。"),
        badge: Cow::Borrowed("STILL WATER · MORNING LIGHT"),
        location: Cow::Borrowed("DOLOMITES · 06:42 AM"),
        width: 2400,
        height: 1600,
        bytes: 801_343,
        format: Cow::Borrowed("JPEG"),
        bits_per_channel: 8,
        has_alpha: false,
        frames: 1,
    },
    PhotoSpec {
        file: Cow::Borrowed("starry-peak.jpg"),
        title: Cow::Borrowed("夜色绽放。"),
        badge: Cow::Borrowed("AFTER DARK · NIGHT STUDY"),
        location: Cow::Borrowed("DOLOMITES · 23:48"),
        width: 2400,
        height: 1601,
        bytes: 813_695,
        format: Cow::Borrowed("JPEG"),
        bits_per_channel: 8,
        has_alpha: false,
        frames: 1,
    },
    PhotoSpec {
        file: Cow::Borrowed("abstract.jpg"),
        title: Cow::Borrowed("色彩流动。"),
        badge: Cow::Borrowed("FLUID COLOUR · STUDIO 07"),
        location: Cow::Borrowed("STUDIO · 15:20 PM"),
        width: 2400,
        height: 1600,
        bytes: 591_318,
        format: Cow::Borrowed("JPEG"),
        bits_per_channel: 8,
        has_alpha: false,
        frames: 1,
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoView {
    pub megapixels: String,
    pub explanation: String,
    pub display_title: String,
    pub identity: String,
    pub dimensions: String,
    pub ratio: String,
    pub colour: &'static str,
    pub depth: String,
    pub size: String,
    pub frames: String,
    pub record_title: String,
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    a.max(1)
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn format_wan_pixels(pixels: u64) -> String {
    let wan = pixels as f64 / 10_000.0;
    if wan >= 100.0 {
        format!("{wan:.0}")
    } else if wan >= 10.0 {
        format!("{wan:.1}")
    } else {
        format!("{wan:.2}")
    }
}

impl PhotoSpec {
    pub fn aspect(&self) -> f64 {
        self.width as f64 / self.height.max(1) as f64
    }

    pub fn info(&self) -> InfoView {
        let pixels = self.width as u64 * self.height as u64;
        let megapixels = if pixels >= 10_000_000 {
            format!("{:.1}", pixels as f64 / 1_000_000.0)
        } else {
            format!("{:.2}", pixels as f64 / 1_000_000.0)
        };
        let orientation = if self.width > self.height {
            tr("横向")
        } else if self.width < self.height {
            tr("纵向")
        } else {
            tr("正方形")
        };
        let divisor = gcd(self.width, self.height);
        let stem = self
            .file
            .rsplit_once('.')
            .map_or(self.file.as_ref(), |(stem, _)| stem);
        InfoView {
            megapixels,
            explanation: tfmt(
                "约 {} 万像素 · MP 即百万像素",
                &[("", &(format_wan_pixels(pixels)))],
            ),
            display_title: stem.replace(['_', '-'], " ").to_ascii_uppercase(),
            identity: format!("{}  ·  {}", self.file.to_ascii_uppercase(), self.format),
            dimensions: format!("{} × {} px", self.width, self.height),
            ratio: format!(
                "{}:{} · {orientation}",
                self.width / divisor,
                self.height / divisor
            ),
            colour: if self.has_alpha {
                "sRGB · RGBA"
            } else {
                "sRGB · RGB"
            },
            depth: format!(
                "{} bit · {}",
                self.bits_per_channel,
                if self.has_alpha {
                    tr("有透明")
                } else {
                    tr("无透明")
                }
            ),
            size: format_bytes(self.bytes),
            frames: format!(
                "{:02} · {}",
                self.frames,
                if self.frames == 1 {
                    tr("单帧")
                } else {
                    tr("多帧")
                }
            ),
            record_title: tfmt("{} 原始文件", &[("", &(self.format))]),
        }
    }
}

/// Probes a user-selected local file into the same display model as built-ins.
/// Built-in labels stay borrowed; per-file names are owned by the spec and are
/// released with its collection instead of being leaked for the whole process.
pub fn local_photo(path: &Path) -> Result<PhotoSpec, String> {
    let path_text = path
        .to_str()
        .ok_or_else(|| tr("路径包含无法编码为 UTF-8 的字符").to_owned())?;
    let path_c = CString::new(path_text.as_bytes()).map_err(|_| tr("路径包含 NUL").to_owned())?;
    let mut facts = StillCoreImageInfo {
        format: 0,
        width: 0,
        height: 0,
        frame_count: 0,
        bits_per_channel: 0,
        color_model: 0,
        orientation: 0,
        flags: 0,
    };
    let status = unsafe { still_core_probe_path(path_c.as_ptr(), &mut facts) };
    if status != 0 {
        return Err(tfmt(
            "无法识别图片格式（still_core {status}）",
            &[("status", &status)],
        ));
    }
    let format = match facts.format {
        FORMAT_JPEG => "JPEG",
        FORMAT_PNG => "PNG",
        FORMAT_WEBP => "WEBP",
        FORMAT_GIF => "GIF",
        FORMAT_BMP => "BMP",
        FORMAT_TIFF => "TIFF",
        FORMAT_QOI => "QOI",
        FORMAT_AVIF => "AVIF",
        FORMAT_HEIF => "HEIC",
        FORMAT_JXL => "JXL",
        FORMAT_PSD => "PSD",
        FORMAT_SVG => "SVG",
        FORMAT_RAW => "RAW",
        FORMAT_JPEG2000 => "JP2K",
        FORMAT_RADIANCE_HDR => "HDR",
        FORMAT_OPENEXR => "EXR",
        _ => "IMAGE",
    };
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_owned());
    let stem = path
        .file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Local image".to_owned());
    let bytes = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    Ok(PhotoSpec {
        file: Cow::Owned(file),
        title: Cow::Owned(stem),
        badge: Cow::Borrowed("LOCAL FILE · ORIGINAL"),
        location: Cow::Borrowed("LOCAL IMAGE"),
        width: facts.width,
        height: facts.height,
        bytes,
        format: Cow::Borrowed(format),
        bits_per_channel: facts.bits_per_channel.max(8),
        has_alpha: facts.flags & IMAGE_FLAG_HAS_ALPHA != 0,
        frames: facts.frame_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocean_and_portrait_facts_match_reference_formatter() {
        let ocean = PHOTOS[0].info();
        assert_eq!(ocean.megapixels, "3.84");
        assert_eq!(ocean.explanation, "约 384 万像素 · MP 即百万像素");
        assert_eq!(ocean.display_title, "OCEAN");
        assert_eq!(ocean.identity, "OCEAN.JPG  ·  JPEG");
        assert_eq!(ocean.dimensions, "2400 × 1600 px");
        assert_eq!(ocean.ratio, "3:2 · 横向");
        assert_eq!(ocean.size, "467.3 KB");

        let architecture = PHOTOS[1].info();
        assert_eq!(architecture.megapixels, "7.35");
        assert_eq!(architecture.ratio, "1200:1531 · 纵向");
        assert_eq!(architecture.display_title, "ARCHITECTURE2");
        assert_eq!(ocean.depth, "8 bit · 无透明");
        assert_eq!(ocean.frames, "01 · 单帧");
        assert_eq!(ocean.record_title, "JPEG 原始文件");
    }

    #[test]
    fn expanded_format_files_reach_the_gpui_model_with_real_facts() {
        let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/still_core/testdata");
        let cases = [
            ("red.avif", "AVIF", 800, 800),
            ("orange.heic", "HEIC", 3000, 4000),
            ("gradient_mesh.jxl", "JXL", 2560, 2560),
            ("sample.psd", "PSD", 256, 256),
            ("shapes_and_text.svg", "SVG", 794, 1123),
            ("synthetic.dng", "RAW", 384, 256),
            ("sample.jp2", "JP2K", 256, 256),
        ];
        for (file, label, width, height) in cases {
            let path = fixture_dir.join(file);
            let photo = local_photo(&path).unwrap_or_else(|error| panic!("{file}: {error}"));
            assert_eq!(
                (photo.format.as_ref(), photo.width, photo.height),
                (label, width, height),
                "{file}"
            );
            assert_eq!(photo.file.as_ref(), file);
            assert!(photo.bytes > 0);
            assert_eq!(photo.frames, 1);
        }
    }
}
