//! Directory companions for a file opened through Explorer / “Open with”.
//!
//! Only direct, supported image files are collected; folders are never
//! traversed recursively. The explicitly opened file stays first so the UI
//! can show it immediately while the remaining images decode sequentially.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// Upper bound protects the existing eager local-photo cache against an
/// accidental directory with thousands of large images.
pub(super) const MAX_DIRECTORY_IMAGES: usize = 256;

const IMAGE_EXTENSIONS: &[&str] = &[
    // Common raster / document formats.
    "jpg", "jpeg", "jpe", "jif", "jfif", "png", "apng", "webp", "gif", "bmp", "dib", "tif", "tiff",
    "qoi", "avif", "heic", "heif", "hif", "jxl", "jp2", "j2k", "j2c", "jpc", "jpx", "jpf", "hdr",
    "pic", "exr", "psd", "psb", "pdd", "svg", "svgz",
    // Camera RAW dialects handled by the core probe; unsupported contents are
    // isolated by the normal per-file decode failure path.
    "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "dng", "raf", "rw2", "orf", "pef", "srw",
    "iiq", "3fr", "ari", "erf", "mos", "mrw", "x3f", "rwl", "raw",
];

fn supported_image_name(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(extension))
        })
}

/// Case-insensitive, numeric-friendly ordering like Explorer's name column.
fn natural_name_cmp(left: &str, right: &str) -> Ordering {
    let left = left.to_lowercase();
    let right = right.to_lowercase();
    let (a, b) = (left.as_bytes(), right.as_bytes());
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let a_start = i;
            let b_start = j;
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let mut a_significant = a_start;
            while a_significant < i && a[a_significant] == b'0' {
                a_significant += 1;
            }
            let mut b_significant = b_start;
            while b_significant < j && b[b_significant] == b'0' {
                b_significant += 1;
            }
            let a_digits = &a[a_significant..i];
            let b_digits = &b[b_significant..j];
            let order = a_digits
                .len()
                .cmp(&b_digits.len())
                .then_with(|| a_digits.cmp(b_digits));
            if order != Ordering::Equal {
                return order;
            }
            // For numerically equal runs, fewer leading zeros first.
            let zero_order = (i - a_start).cmp(&(j - b_start));
            if zero_order != Ordering::Equal {
                return zero_order;
            }
            continue;
        }
        let order = a[i].cmp(&b[j]);
        if order != Ordering::Equal {
            return order;
        }
        i += 1;
        j += 1;
    }
    a.len().cmp(&b.len())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Returns the explicitly opened file first, followed by direct sibling
/// images in natural filename order. Unreadable directories simply yield the
/// original file. The original is de-duplicated case-insensitively.
pub(super) fn discover(path: &Path) -> (Vec<PathBuf>, usize) {
    let original = path.to_path_buf();
    let Some(parent) = path.parent() else {
        return (vec![original], 1);
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return (vec![original], 1);
    };
    let original_key = crate::session::path_key(path);
    let mut siblings = Vec::new();
    for entry in entries.flatten() {
        let candidate = entry.path();
        if !supported_image_name(&candidate) {
            continue;
        }
        let is_file = entry
            .file_type()
            .map(|kind| kind.is_file() || kind.is_symlink())
            .unwrap_or(false);
        if !is_file || crate::session::path_key(&candidate) == original_key {
            continue;
        }
        siblings.push(candidate);
    }
    siblings.sort_by(|a, b| natural_name_cmp(&file_name(a), &file_name(b)));
    let discovered = siblings.len().saturating_add(1);
    siblings.truncate(MAX_DIRECTORY_IMAGES.saturating_sub(1));
    siblings.insert(0, original);
    (siblings, discovered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_handles_mixed_case_and_numbers() {
        let mut names = vec![
            "IMG_10.JPG",
            "img_2.jpg",
            "Img_1.jpg",
            "beta.png",
            "Alpha.png",
        ];
        names.sort_by(|a, b| natural_name_cmp(a, b));
        assert_eq!(
            names,
            [
                "Alpha.png",
                "beta.png",
                "Img_1.jpg",
                "img_2.jpg",
                "IMG_10.JPG"
            ]
        );
    }

    #[test]
    fn recognizes_current_core_formats_but_not_documents() {
        for name in [
            "a.JPG", "a.jpeg", "a.png", "a.webp", "a.gif", "a.bmp", "a.tif", "a.qoi", "a.avif",
            "a.heic", "a.heif", "a.hif", "a.jxl", "a.jp2", "a.hdr", "a.exr", "a.psd", "a.svg",
            "a.dng", "a.cr3", "a.nef", "a.arw", "a.raf",
        ] {
            assert!(supported_image_name(Path::new(name)), "{name}");
        }
        for name in [
            "notes.txt",
            "document.pdf",
            "shortcut.lnk",
            "desktop.ini",
            ".jpg",
        ] {
            assert!(!supported_image_name(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn discovery_is_direct_non_recursive_and_keeps_original_first() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("still-sibling-test-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        for name in [
            "IMG_10.JPG",
            "img_2.jpg",
            "img_1.png",
            "notes.txt",
            "cover.psd",
        ] {
            std::fs::write(dir.join(name), b"fixture").unwrap();
        }
        std::fs::write(dir.join("nested").join("hidden-child.jpg"), b"fixture").unwrap();
        let original = dir.join("img_2.jpg");
        let (found, discovered) = discover(&original);
        assert_eq!(discovered, 4);
        assert_eq!(found.len(), 4);
        assert_eq!(found[0], original);
        assert_eq!(
            found[1..]
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            ["cover.psd", "img_1.png", "IMG_10.JPG"]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
