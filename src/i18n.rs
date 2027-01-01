//! 界面语言：简体中文（默认）与英文。
//!
//! 中文原文就是词条键：`tr("设置")` 在中文界面原样返回，在英文界面查表返回
//! 对应英文。带插值的动态文案用 `tfmt("共 {count} 张", &[("count", &count)])`，
//! 模板里的 `{name}` 占位符在两个语言中同名，英文译文可以按自己的语序重排。
//! 查不到译文时回退中文原文，绝不 panic、不显示空串。

use std::fmt::Display;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Language {
    #[default]
    ZhCn,
    En,
}

impl Language {
    pub(crate) const ALL: [Language; 2] = [Language::ZhCn, Language::En];

    /// 持久化到 settings-v1.txt 的稳定键，不随界面语言变化。
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-cn",
            Self::En => "en-us",
        }
    }

    pub(crate) fn from_key(value: &str) -> Option<Self> {
        match value {
            "zh-cn" => Some(Self::ZhCn),
            "en-us" => Some(Self::En),
            _ => None,
        }
    }

    /// 语言选项总是用该语言自己的名字显示，不随当前界面语言翻译。
    pub(crate) fn native_name(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::En => "English",
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub(crate) fn language() -> Language {
    if CURRENT.load(Ordering::Relaxed) == 0 {
        Language::ZhCn
    } else {
        Language::En
    }
}

pub(crate) fn set_language(language: Language) {
    CURRENT.store(
        match language {
            Language::ZhCn => 0,
            Language::En => 1,
        },
        Ordering::Relaxed,
    );
}

pub(crate) fn is_en() -> bool {
    language() == Language::En
}

/// 按当前界面语言取静态文案。
pub(crate) fn tr(zh: &'static str) -> &'static str {
    text_for(language(), zh)
}

/// 纯函数版本，便于测试不触碰全局状态。
pub(crate) fn text_for(language: Language, zh: &'static str) -> &'static str {
    match language {
        Language::ZhCn => zh,
        Language::En => english(zh).unwrap_or(zh),
    }
}

/// 动态模板：中文原文里用 `{name}` 标记插值点，英文译文可同序或重排。
pub(crate) fn tfmt(zh: &'static str, args: &[(&str, &dyn Display)]) -> String {
    fill_template(tr(zh), args)
}

/// 与 `tfmt` 相同但直接用给定语言，供测试使用。
pub(crate) fn fill_template(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut next_positional = 0usize;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push('{');
            out.push_str(after);
            return out;
        };
        let name = &after[..close];
        if name.is_empty() {
            match args.get(next_positional) {
                Some((_, value)) => {
                    next_positional += 1;
                    let _ = write!(out, "{value}");
                }
                None => out.push_str("{}"),
            }
        } else {
            match args.iter().find(|(key, _)| *key == name) {
                Some((_, value)) => {
                    let _ = write!(out, "{value}");
                }
                None => {
                    out.push('{');
                    out.push_str(name);
                    out.push('}');
                }
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

fn english(zh: &str) -> Option<&'static str> {
    Some(match zh {
        // —— 通用 ——
        "取消" => "Cancel",
        "应用" => "Apply",
        "关闭" => "Close",
        "恢复默认" => "Reset",
        "重试" => "Retry",
        "上一张" => "Previous",
        "下一张" => "Next",
        "打开图片" => "Open Image",
        "打开设置" => "Open Settings",
        "最小化窗口" => "Minimize",
        "最大化窗口" => "Maximize",
        "还原窗口" => "Restore",
        "最大化或还原窗口" => "Maximize or restore",
        "关闭窗口" => "Close Window",
        "收藏当前照片（F）" => "Favorite this photo (F)",
        "取消收藏（F）" => "Remove from favorites (F)",
        "幻灯片播放（F5）" => "Slideshow (F5)",
        // —— 各模块词条（由 en_part*.txt 生成，保持与源码 tr()/tfmt() 原文一致）——
        "无法访问文件夹：{error}" => "Cannot access folder: {error}",
        "所选路径不是文件夹" => "The selected path is not a folder",
        "这个文件夹里没有找到可读取的图片" => {
            "No readable images were found in this folder"
        }
        "文件夹中的图片都没有成功解码" => {
            "None of the images in this folder could be decoded"
        }
        "无法制作相册封面：{error}" => "Cannot build album cover: {error}",
        "无法解码相册封面「{}」：{error}" => "Cannot decode album cover “{}”: {error}",
        "无法启动相册封面解码：{error}" => "Cannot start album cover decoding: {error}",
        "相册墙纹理尺寸不符：{}×{}，应为 {}×{}" => {
            "Album wall texture size mismatch: {}×{}, expected {}×{}"
        }
        "相册封面「{}」解码线程异常退出" => {
            "Album cover “{}” decode thread exited unexpectedly"
        }
        "打开相册「{title}」，共 {count} 张" => "Open album “{title}” with {count} photos",
        "共 {count} 张" => "Photos: {count}",
        "上一页" => "Previous Page",
        "下一页" => "Next Page",
        "导入文件夹，读取其中的全部图片" => {
            "Import a folder and read every image inside"
        }
        "正在读取文件夹…" => "Reading folder…",
        "导入文件夹" => "Import Folder",
        "静帧 STILL 相册墙" => "STILL Album Wall",
        "相册墙暂不可用：{error}" => "Album wall is unavailable: {error}",
        "打开照片「{label}」" => "Open photo “{label}”",
        "一张照片，一次凝视。" => "One photo, one long look.",
        "五张照片，五种凝视。" => "Five photos, five ways of looking.",
        "十张照片，十次凝视。" => "Ten photos, ten ways of looking.",
        "每一张照片，都是一次凝视。" => "Every photo is its own quiet gaze.",
        "万物" => "All things",
        "有光。" => "in light.",
        "静帧 STILL 相册「{title}」详情" => "STILL album “{title}” detail",
        "返回相册墙" => "Back to Album Wall",
        "点选一张照片，查看原始大图" => "Select a photo to view it in full",
        "无法生成环境背景" => "Could not build the ambient background",
        "无法缓存环境配方" => "Could not cache the ambient recipe",
        "解析图片元数据时发生内部错误" => {
            "Internal error while reading image metadata"
        }
        "生成恢复缩略图时发生内部错误" => {
            "Internal error while building a restore thumbnail"
        }
        "正在恢复上次会话…" => "Restoring your last session…",
        "没有可读取的图片" => "No readable images",
        "无法恢复图片：{detail}" => "Cannot restore photos: {detail}",
        "已恢复上次会话 · {accepted} 张照片" => "Session restored · {accepted} photos",
        "已恢复上次会话 · {accepted} 张照片，跳过 {} 个无法读取的文件" => {
            "Session restored · {accepted} photos, skipped {} unreadable files"
        }
        "请分开拖入：多张图片作为查看列表，一个或多个文件夹作为相册导入" => {
            "Drop images and folders separately: images open as a viewing list, folders import as albums"
        }
        "已打开 1 张图片" => "Opened 1 photo",
        "正在读取 {requested} 张同目录图片…" => {
            "Reading {requested} images from the same folder…"
        }
        "已打开 1 张图片，跳过 {} 个无法读取的文件" => {
            "Opened 1 photo, skipped {} unreadable files"
        }
        "已打开 {} 张图片" => "Opened {} photos",
        "已打开 {} 张图片，跳过 {} 个无法读取的文件" => {
            "Opened {} photos, skipped {} unreadable files"
        }
        "无法打开图片：没有可读取的图片" => "Cannot open images: no readable images",
        "已打开 {accepted} 张图片" => "Opened {accepted} photos",
        "已打开 {accepted} 张图片，跳过 {} 个无法读取的文件" => {
            "Opened {accepted} photos, skipped {} unreadable files"
        }
        "该路径已失效，源文件已移动或删除" => {
            "This path is no longer valid — the file was moved or deleted"
        }
        "正在打开图片…" => "Opening photo…",
        "正在打开 {total} 张图片…" => "Opening {total} photos…",
        "已恢复上次会话 · {opened} 张照片" => "Session restored · {opened} photos",
        "已打开 {opened} 张图片" => "Opened {opened} photos",
        "已打开 {opened} 张图片，跳过 {failed} 个无法读取的文件" => {
            "Opened {opened} photos, skipped {failed} unreadable files"
        }
        "无法打开图片：{detail}" => "Cannot open images: {detail}",
        "无法加载完整原图：{error}" => "Cannot load the full-resolution image: {error}",
        "无法生成放大视图：{error}" => "Cannot build the zoomed view: {error}",
        "当前视口尚未准备好" => "The viewport isn't ready yet",
        "100% · 一个图像像素对应一个物理显示像素" => {
            "100% · one image pixel per physical display pixel"
        }
        "仅本次查看 · {summary}" => "This session only · {summary}",
        "收藏已在本次生效，但保存失败：{error}" => {
            "Favorites applied for this session, but saving failed: {error}"
        }
        "收藏列表已空，已回到全部照片" => "No favorites left — showing all photos",
        "收藏中有 {missing} 个文件已失效，没有可查看的照片" => {
            "{missing} favorites are missing on disk — no photos to show"
        }
        "还没有收藏；按 F 或点击心形收藏当前照片" => {
            "No favorites yet — press F or click the heart to favorite this photo"
        }
        "只看收藏 · {} 张可用" => "Favorites only · {} available",
        "无法删除相册：{error}" => "Cannot delete album: {error}",
        "已删除相册「{}」· 原图片未删除" => {
            "Album “{}” deleted · original photos untouched"
        }
        "无法打开本地预览缓存：{error}" => {
            "Cannot open the local preview cache: {error}"
        }
        "导入此文件夹" => "Import This Folder",
        "已导入「{name}」· {count} 张，跳过 {skipped} 个无法读取的文件" => {
            "Imported “{name}” · {count} photos, skipped {skipped} unreadable files"
        }
        "已导入「{name}」· {count} 张" => "Imported “{name}” · {count} photos",
        "导入失败：{error}" => "Import failed: {error}",
        "正在后台注册 STILL 并自动写入图片关联…" => {
            "Registering STILL and setting image associations in the background…"
        }
        "已自动设为默认看图程序（{}/{} 种格式），防篡改守护已开启。" => {
            "STILL is now the default image viewer ({}/{} formats); tamper protection is on."
        }
        "已登记为图片打开方式并确认 {}/{} 种；{} 受 Windows 保护，需在默认应用设置中确认一次。" => {
            "Registered as an image viewer and confirmed {}/{} formats; {} are protected by Windows and need a one-time confirmation in Default Apps."
        }
        " 已打开设置。" => " Settings opened.",
        "自动设置默认看图未完成：{error}" => {
            "Could not finish setting STILL as the default viewer: {error}"
        }
        "防篡改守护已开启：发现默认看图被改写会自动恢复。" => {
            "Tamper protection on: if the default viewer is changed, STILL restores it automatically."
        }
        "防篡改守护已暂停；STILL 仍保留为当前关联程序。" => {
            "Tamper protection paused; STILL stays registered as the current viewer."
        }
        "无法定位 STILL 程序路径：{error}" => {
            "Cannot locate the STILL executable: {error}"
        }
        "，{remaining} 项受系统保护待处理" => {
            ", {remaining} protected by Windows pending"
        }
        "检测到 {} 改写 {}，已自动恢复 STILL（恢复 {} 项{}），防篡改守护继续运行。" => {
            "Detected that {} changed {}; STILL was restored automatically ({} items restored{}), and tamper protection continues."
        }
        "已自动将 STILL 默认看图注册更新到当前程序路径。" => {
            "STILL's default-viewer registration now points to the current program path."
        }
        "防篡改恢复暂时失败：{error}" => "Tamper recovery failed temporarily: {error}",
        "内置相册不可删除" => "Built-in albums can't be deleted",
        "当前画面尚未准备完成" => "The current frame isn't ready yet",
        "已复制当前画面" => "Copied the current frame",
        "找不到原始文件" => "Original file not found",
        "已复制原始文件" => "Copied the original file",
        "找不到文件路径" => "File path not found",
        "已复制文件路径" => "Copied the file path",
        "找不到本地文件" => "Local file not found",
        "无法打开资源管理器：{error}" => "Cannot open File Explorer: {error}",
        "当前文件没有可预览的 HDR 原始数据" => {
            "This file has no HDR original data to preview"
        }
        "在线壁纸传输线程意外结束。" => {
            "The online wallpaper transfer thread ended unexpectedly."
        }
        "无法启动在线壁纸网络线程：{error}" => {
            "Cannot start the online wallpaper network thread: {error}"
        }
        "这张自托管壁纸已不在当前列表中。" => {
            "This self-hosted wallpaper is no longer in the current list."
        }
        "壁纸详情传输线程意外结束。" => {
            "The wallpaper detail transfer thread ended unexpectedly."
        }
        "无法启动壁纸详情网络线程：{error}" => {
            "Cannot start the wallpaper detail network thread: {error}"
        }
        "选择在线壁纸下载文件夹" => "Choose a folder for the online wallpaper download",
        "壁纸下载线程意外结束。" => "The wallpaper download thread ended unexpectedly.",
        "无法启动壁纸下载线程：{error}" => {
            "Cannot start the wallpaper download thread: {error}"
        }
        "选择壁纸下载文件夹" => "Choose a folder for the wallpaper download",
        "未选择壁纸" => "No wallpaper selected",
        "选择要上传的壁纸" => "Choose wallpapers to upload",
        "无法打开文件选择器" => "Cannot open the file picker",
        "上传失败 · 跳过 {count} 张" => "Upload failed · skipped {count}",
        "已上传 {count} 张" => "Uploaded {count}",
        "已上传 {count} 张 · 跳过 {failed} 张" => "Uploaded {count} · skipped {failed}",
        "无法打开剪贴板：{e}" => "Cannot open the clipboard: {e}",
        "无法清空剪贴板：{e}" => "Cannot clear the clipboard: {e}",
        "无法分配剪贴板内存：{e}" => "Cannot allocate clipboard memory: {e}",
        "无法锁定剪贴板内存" => "Cannot lock clipboard memory",
        "无法写入剪贴板：{e}" => "Cannot write to the clipboard: {e}",
        "当前平台剪贴板后端尚未接入" => {
            "Clipboard support isn't available on this platform yet"
        }
        "相册菜单" => "Album menu",
        "打开相册" => "Open Album",
        "删除相册" => "Delete Album",
        "图片菜单" => "Photo menu",
        "退出全屏" => "Exit Full Screen",
        "全屏查看" => "View Full Screen",
        "停止幻灯片" => "Stop Slideshow",
        "适应窗口" => "Fit to Window",
        "实际大小 100% · 返回" => "Actual Size 100% · Back",
        "实际大小 100%（1）" => "Actual Size 100% (1)",
        "顺时针旋转 90°（R）" => "Rotate 90° Clockwise (R)",
        "水平翻转（X）" => "Flip Horizontal (X)",
        "垂直翻转（Y）" => "Flip Vertical (Y)",
        "重置查看方向" => "Reset Orientation",
        "原始 HDR" => "Original HDR",
        "显示全部照片" => "Show All Photos",
        "只看收藏（Ctrl+F）" => "Favorites Only (Ctrl+F)",
        "另存副本与分享…" => "Save a Copy & Share…",
        "复制图片" => "Copy Image",
        "复制文件" => "Copy File",
        "复制文件路径" => "Copy File Path",
        "在资源管理器中显示" => "Show in File Explorer",
        "拖动缩放照片" => "Drag to zoom photo",
        "图片全屏查看" => "Full-screen photo view",
        "静帧 STILL 看图" => "STILL photo viewer",
        "查看 {}" => "View {}",
        "体积小，适合聊天与邮件分享" => "Small files, great for chat and email",
        "有损压缩，透明通道保持无损" => "Lossy compression, alpha kept lossless",
        "无损 RGBA，完整保留透明" => "Lossless RGBA, full transparency",
        "导出位置不是可用文件夹" => "The export location is not a usable folder",
        "无法为批量导出生成不冲突的文件名" => {
            "Cannot generate non-conflicting filenames for batch export"
        }
        "目标文件已存在，未覆盖：{}" => {
            "Destination already exists, not overwritten: {}"
        }
        "导出目录不存在" => "The export folder does not exist",
        "无法创建导出临时文件：{error}" => "Cannot create the export temp file: {error}",
        "写入导出临时文件失败：{error}" => {
            "Failed to write the export temp file: {error}"
        }
        "提交导出文件失败：{error}" => "Failed to finalize the exported file: {error}",
        "目标与原文件相同；请选择新的文件名" => {
            "Destination matches the original file; choose a new filename"
        }
        "无法解码完整原图：{error}" => {
            "Cannot decode the full-resolution original: {error}"
        }
        "原始尺寸" => "Original Size",
        "当前照片" => "Current Photo",
        "当前列表全部 {count} 张" => "All {count} photos in the list",
        "PNG 为无损编码，质量选项不生效；透明通道完整保留。" => {
            "PNG is lossless, so quality doesn't apply; transparency is fully preserved."
        }
        "JPEG 不保存透明通道，透明区域会合成到暖白底；质量越高，文件越大。" => {
            "JPEG has no alpha channel — transparent areas are composited onto a warm white background; higher quality means larger files."
        }
        "WebP 使用有损 RGB 压缩并保留透明通道；质量越高，文件越大。" => {
            "WebP uses lossy RGB compression while keeping transparency; higher quality means larger files."
        }
        "批处理选择一个目标文件夹，逐张编码；每个文件都使用新的不冲突名称。" => {
            "Batch mode picks one destination folder and encodes each photo with a new, non-conflicting name."
        }
        "使用系统保存对话框选择新文件名；当前照片的旋转／翻转会写入副本。" => {
            "Choose a new filename in the system save dialog; the current rotation and flips are baked into the copy."
        }
        "使用系统保存对话框选择新文件名；当前照片会按解码后的原始方向输出。" => {
            "Choose a new filename in the system save dialog; the copy is written in the original decoded orientation."
        }
        "正在后台处理 {done} / {total}…" => {
            "Processing in the background {done} / {total}…"
        }
        "后台继续" => "Continue in Background",
        "选择文件夹并导出" => "Choose Folder & Export",
        "选择位置并另存副本" => "Choose Location & Save Copy",
        "另存副本与分享" => "Save a Copy & Share",
        "编码完成后原子写入新文件；原图始终只读。" => {
            "New files are written atomically after encoding; the original stays read-only."
        }
        "输出格式" => "Output Format",
        "压缩质量" => "Compression Quality",
        "PNG 无损" => "PNG lossless",
        "{}% · 可调" => "{}% · adjustable",
        "尺寸上限" => "Size Limit",
        "按长边等比缩小，不放大" => "Scale down by the long edge, never enlarge",
        "导出范围" => "Export Scope",
        "批处理 · 逐张报告" => "Batch · per-photo report",
        "单张 · 写入当前查看方向" => "Single · current view orientation",
        "单张 · 按原始方向" => "Single · original orientation",
        "副本正在后台导出" => "Copy is exporting in the background",
        "选择副本导出文件夹" => "Choose a folder for the export copy",
        "目标与原文件相同；请选择新的文件名，原文件不会被覆盖。" => {
            "Destination matches the original; choose a new filename — the original is never overwritten."
        }
        "目标文件已存在；请选择新的文件名，已有文件不会被覆盖。" => {
            "Destination already exists; choose a new filename — existing files are never overwritten."
        }
        "所选导出目录不存在" => "The chosen export folder does not exist",
        "当前列表没有可导出的图片" => "No exportable photos in the current list",
        "新副本" => "New Copy",
        "已另存副本：{name}" => "Copy saved: {name}",
        "已另存 {} 张副本，原图未改动" => "Saved {} copies; originals untouched",
        "导出未完成：成功 {} / {total}" => "Export incomplete: {} / {total} succeeded",
        "成功 {} 张，失败 {} 张：{}" => "{} succeeded, {} failed: {}",
        "设为默认看图程序目前只支持 Windows" => {
            "Setting the default image viewer is currently Windows-only"
        }
        "Windows 未接受自动写入（{} 项失败），关联未改变" => {
            "Windows rejected the automatic changes ({} failed); associations are unchanged"
        }
        "默认应用设置目前只支持 Windows" => {
            "Default Apps settings are currently Windows-only"
        }
        "无法打开 Windows 默认应用设置：{last}" => {
            "Cannot open Windows Default Apps: {last}"
        }
        "无法创建默认看图守护目录：{error}" => {
            "Cannot create the default-viewer guard folder: {error}"
        }
        "无法保存默认看图守护状态：{error}" => {
            "Cannot save the default-viewer guard state: {error}"
        }
        "找不到 STILL 配置目录" => "Cannot find the STILL config folder",
        "百度网盘" => "Baidu Netdisk",
        "夸克" => "Quark",
        "2345看图王" => "2345 Pic Viewer",
        "未指定程序" => "Unspecified app",
        "缺少内置旧版 Windows 关联引擎 SFTA.ps1" => {
            "The built-in legacy Windows association engine SFTA.ps1 is missing"
        }
        "无法启动旧版 Windows 关联引擎：{error}" => {
            "Cannot start the legacy Windows association engine: {error}"
        }
        "旧版 Windows 关联引擎异常退出（{}）：{}" => {
            "The legacy Windows association engine exited unexpectedly ({}): {}"
        }
        "无输出" => "no output",
        "找不到当前 STILL 可执行文件" => "Cannot find the running STILL executable",
        "程序路径包含无法登记的引号" => {
            "The program path contains quotes that cannot be registered"
        }
        "静帧 STILL · 本地看图软件" => "STILL · Local Photo Viewer",
        "STILL 图片" => "STILL Image",
        "用静帧 STILL 打开" => "Open with STILL",
        "静帧 STILL" => "STILL",
        "无法创建关联注册表项 {path}：{status}" => {
            "Cannot create association registry key {path}: {status}"
        }
        "无法写入关联值 {path}：{result}" => {
            "Cannot write association value {path}: {result}"
        }
        "无法创建关联标记 {path}：{status}" => {
            "Cannot create association marker {path}: {status}"
        }
        "无法写入关联标记 {path}：{result}" => {
            "Cannot write association marker {path}: {result}"
        }
        "无法创建网络客户端：{error}" => "Cannot create the HTTP client: {error}",
        "快\u{200a}门" => "Shutter",
        "感\u{200a}光" => "ISO",
        "画\u{200a}幅" => "Frame",
        "文\u{200a}件" => "File",
        "尺\u{200a}寸" => "Size",
        "色\u{200a}彩" => "Color",
        "帧\u{200a}数" => "Frames",
        "位置未记录" => "Location not recorded",
        "视频时长" => "Duration",
        "视频数据大小" => "Video data size",
        "文件内偏移" => "Offset in file",
        "封面时间点" => "Cover timestamp",
        "资产标识" => "Asset ID",
        "动态照片" => "Live Photo",
        "类型" => "Type",
        "容器" => "Container",
        "规格" => "Profile",
        "版本代码" => "Version code",
        "存储方式" => "Storage",
        "源文件大小" => "Source file size",
        "动态视频" => "Motion video",
        "关联文件" => "Paired file",
        "配对视频" => "Paired video",
        "正常" => "Normal",
        "水平镜像" => "Mirror horizontal",
        "旋转 180°" => "Rotate 180°",
        "垂直镜像" => "Mirror vertical",
        "转置" => "Transpose",
        "顺时针 90°" => "Rotate 90° CW",
        "反转" => "Transverse",
        "逆时针 90°" => "Rotate 90° CCW",
        "未记录" => "Not recorded",
        "未校准（Uncalibrated）" => "Uncalibrated",
        "拍摄设备" => "Gear",
        "相机" => "Camera",
        "镜头" => "Lens",
        "相机软件" => "Camera software",
        "曝光参数" => "Exposure",
        "焦距" => "Focal length",
        "35mm 等效" => "35mm equiv.",
        "光圈" => "Aperture",
        "快门" => "Shutter",
        "感光度" => "ISO",
        "曝光补偿" => "Exposure comp.",
        "RAW 文件" => "RAW File",
        "格式" => "Format",
        "位深" => "Bit depth",
        "像素尺寸" => "Dimensions",
        "像素总数" => "Total pixels",
        "帧结构" => "Frames",
        "透明通道" => "Alpha",
        "有" => "Yes",
        "无" => "No",
        "EXIF 色彩空间" => "EXIF color space",
        "显影显示色彩" => "Display color",
        "方向" => "Orientation",
        "拍摄时间" => "Captured",
        "文件大小" => "File size",
        "文件名" => "File name",
        "查看原始HDR" => "View original HDR",
        "原始HDR" => "Original HDR",
        "查看动态照片信息" => "View Live Photo info",
        "查看 RAW 详细信息" => "View RAW details",
        "详细信息" => "Details",
        "光线记录与照片参数" => "Light reading & photo data",
        "光\u{200a}线\u{200a}记\u{200a}录\u{200a} · {}" => "LIGHT READING · {}",
        "平\u{200a}均\u{200a}亮\u{200a}度" => "Mean",
        "中\u{200a}位\u{200a}亮\u{200a}度" => "Median",
        "暗\u{200a}部\u{200a}占\u{200a}比" => "Shadows",
        "高\u{200a}光\u{200a}占\u{200a}比" => "Highlights",
        "当前图片 RGB 直方图" => "RGB histogram of the current photo",
        "色\u{200a}彩\u{200a}直\u{200a}方\u{200a}图 · HISTOGRAM" => "HISTOGRAM",
        "RAW 详细信息" => "RAW Details",
        "只读元数据 · 不修改原始文件" => {
            "Read-only metadata · the original file is never modified"
        }
        "关闭 RAW 详细信息" => "Close RAW details",
        "动态照片信息" => "Live Photo Info",
        "只读容器元数据 · 不修改原始文件" => {
            "Read-only container metadata · the original file is never modified"
        }
        "关闭动态照片信息" => "Close Live Photo info",
        "找不到可写图库目录" => "Cannot find a writable library folder",
        "十六进制字段长度为奇数" => "Hex field has odd length",
        "十六进制字段含非法字符" => "Hex field contains invalid characters",
        "十六进制字段不是 UTF-8" => "Hex field is not valid UTF-8",
        "路径包含无法持久化的字符：{}" => {
            "Path contains characters that cannot be persisted: {}"
        }
        "缓存文件没有父目录" => "Cache file has no parent folder",
        "无法创建缓存目录：{error}" => "Cannot create the cache folder: {error}",
        "无法创建缓存临时文件：{error}" => "Cannot create the cache temp file: {error}",
        "无法刷新缓存临时文件：{error}" => "Cannot flush the cache temp file: {error}",
        "无法提交缓存文件：{error}" => "Cannot commit the cache file: {error}",
        "缓存纹理宽度非法" => "Invalid cached texture width",
        "缓存纹理高度非法" => "Invalid cached texture height",
        "缓存纹理尺寸超出范围：{width}×{height}" => {
            "Cached texture size out of range: {width}×{height}"
        }
        "解码纹理没有 CPU 像素" => "Decoded texture has no CPU pixels",
        "缓存纹素长度不符：{}，应为 {expected}" => {
            "Cached texel length mismatch: {}, expected {expected}"
        }
        "写入预览缓存失败：{error}" => "Failed to write the preview cache: {error}",
        "读取缓存头失败：{error}" => "Failed to read the cache header: {error}",
        "缓存文件标识不符" => "Cache file signature mismatch",
        "缓存尺寸超出范围：{width}×{height}" => {
            "Cached size out of range: {width}×{height}"
        }
        "缓存像素长度超出上限" => "Cached pixel length exceeds the limit",
        "无法打开缓存「{}」：{error}" => "Cannot open cache “{}”: {error}",
        "无法读取缓存大小：{error}" => "Cannot read the cache size: {error}",
        "缓存「{}」大小为{actual}，应为{expected}" => {
            "Cache “{}” is {actual} bytes, expected {expected}"
        }
        "读取缓存像素失败：{error}" => "Failed to read cached pixels: {error}",
        "缓存「{}」像素长度为{}，应为{expected}" => {
            "Cache “{}” pixel length is {}, expected {expected}"
        }
        "导入纹理数量与照片数量不符" => {
            "Imported texture count does not match photo count"
        }
        "图库清单提前结束，缺少{key}" => "Library manifest ended early; missing {key}",
        "图库清单字段格式错误：{line}" => "Malformed library manifest line: {line}",
        "图库清单期望{key}，实际为{actual}" => {
            "Library manifest expected {key}, found {actual}"
        }
        "图库清单数字字段无效：{key}" => {
            "Invalid numeric field in library manifest: {key}"
        }
        "图库清单版本不受支持" => "Unsupported library manifest version",
        "图库相册数量超出上限" => "Library album count exceeds the limit",
        "图库照片数量超出上限" => "Library photo count exceeds the limit",
        "图库照片事实字段无效" => "Invalid photo facts in library manifest",
        "图库清单包含重复相册" => "Library manifest contains a duplicate album",
        "图库清单末尾存在多余内容" => {
            "Trailing content at the end of the library manifest"
        }
        "无法读取图库清单：{error}" => "Cannot read the library manifest: {error}",
        "图库清单超出大小上限" => "Library manifest exceeds the size limit",
        "写入图库清单失败：{error}" => "Failed to write the library manifest: {error}",
        "清理相册墙缓存失败：{error}" => "Failed to clean album wall cache: {error}",
        "「{}」有{}张照片，但只有{}张本地预览" => {
            "“{}” has {} photos, but only {} local previews"
        }
        "缓存「{}」尺寸与清单不符" => "Cache “{}” size does not match the manifest",
        "静帧 STILL 极简看图" => "STILL minimal viewer",
        "切换到{label}模式" => "Switch to {label}",
        "展陈" => "Exhibition",
        "精简" => "Minimal",
        "相册" => "Albums",
        "壁纸" => "Wallpaper",
        "静帧  STILL" => "STILL",
        "横向" => "Landscape",
        "纵向" => "Portrait",
        "正方形" => "Square",
        "约 {} 万像素 · MP 即百万像素" => "≈ {} megapixels · MP = million pixels",
        "有透明" => "With alpha",
        "无透明" => "No alpha",
        "单帧" => "Single frame",
        "多帧" => "Multi-frame",
        "{} 原始文件" => "{} original",
        "路径包含无法编码为 UTF-8 的字符" => {
            "Path contains characters that cannot be encoded as UTF-8"
        }
        "路径包含 NUL" => "Path contains NUL",
        "无法识别图片格式（still_core {status}）" => {
            "Unrecognized image format (still_core {status})"
        }
        "当前平台尚未接入动态照片播放后端" => {
            "Live Photo playback isn't available on this platform yet"
        }
        "动态视频文件不存在：{}" => "Motion video file not found: {}",
        "动态照片播放线程异常退出" => "Live Photo playback thread exited unexpectedly",
        "无法创建动态播放线程：{error}" => {
            "Cannot create the motion playback thread: {error}"
        }
        "视频帧尺寸溢出" => "Video frame size overflow",
        "视频帧缓冲尺寸不符：{}×{} / {} bytes" => {
            "Video frame buffer size mismatch: {}×{} / {} bytes"
        }
        "无法创建视频 RenderImage" => "Cannot create the video RenderImage",
        "Media Foundation 初始化失败：{error}" => {
            "Media Foundation initialization failed: {error}"
        }
        "MFCreateAttributes 未返回属性对象" => {
            "MFCreateAttributes returned no attribute object"
        }
        "启用视频处理失败：{error}" => "Failed to enable video processing: {error}",
        "无法打开视频：{error}" => "Cannot open the video: {error}",
        "选择视频流失败：{error}" => "Failed to select the video stream: {error}",
        "启用视频流失败：{error}" => "Failed to enable the video stream: {error}",
        "设置视频主类型失败：{error}" => "Failed to set the video major type: {error}",
        "设置 RGB32 输出失败：{error}" => "Failed to set RGB32 output: {error}",
        "系统无法把视频转换为 RGB32：{error}" => {
            "Windows cannot convert the video to RGB32: {error}"
        }
        "读取视频输出格式失败：{error}" => {
            "Failed to read the video output format: {error}"
        }
        "读取视频帧尺寸失败：{error}" => "Failed to read the video frame size: {error}",
        "视频输出尺寸为 0" => "Video output size is 0",
        "选择音频流失败：{error}" => "Failed to select the audio stream: {error}",
        "设置音频主类型失败：{error}" => "Failed to set the audio major type: {error}",
        "设置 PCM 输出失败：{error}" => "Failed to set PCM output: {error}",
        "设置音频声道失败：{error}" => "Failed to set the audio channels: {error}",
        "设置音频采样率失败：{error}" => "Failed to set the audio sample rate: {error}",
        "设置音频位深失败：{error}" => "Failed to set the audio bit depth: {error}",
        "设置音频块对齐失败：{error}" => {
            "Failed to set the audio block alignment: {error}"
        }
        "设置音频码率失败：{error}" => "Failed to set the audio bitrate: {error}",
        "系统无法转换音频为 PCM：{error}" => {
            "Windows cannot convert the audio to PCM: {error}"
        }
        "读取音频帧失败：{error}" => "Failed to read an audio frame: {error}",
        "读取音频缓冲失败：{error}" => "Failed to read the audio buffer: {error}",
        "读取音频长度失败：{error}" => "Failed to read the audio length: {error}",
        "锁定音频缓冲失败：{error}" => "Failed to lock the audio buffer: {error}",
        "视频帧转连续缓冲失败：{error}" => {
            "Failed to copy the video frame to a contiguous buffer: {error}"
        }
        "读取视频帧长度失败：{error}" => "Failed to read the video frame length: {error}",
        "锁定视频帧失败：{error}" => "Failed to lock the video frame: {error}",
        "视频帧缓冲为空" => "Video frame buffer is empty",
        "视频行字节溢出" => "Video row byte overflow",
        "视频帧跨度溢出" => "Video frame stride overflow",
        "视频帧缓冲过短：{length} < {required}（{}×{} stride={}）" => {
            "Video frame buffer too short: {length} < {required} ({}×{}, stride={})"
        }
        "读取视频帧失败：{error}" => "Failed to read a video frame: {error}",
        "视频没有可解码的画面帧" => "The video has no decodable frames",
        "水平翻转" => "Flip Horizontal",
        "垂直翻转" => "Flip Vertical",
        "原始方向" => "Original orientation",
        "像素尺寸溢出" => "Pixel size overflow",
        "RGBA 像素长度与尺寸不符" => "RGBA pixel length does not match dimensions",
        "Windows build {} 不支持系统亚克力（需要 17763+）" => {
            "Windows build {} does not support system acrylic (17763+ required)"
        }
        "拒绝下载未列入在线壁纸目录的地址。" => {
            "Refused to download an address not listed in the online wallpaper catalog."
        }
        "在线壁纸地址无效。" => "The online wallpaper address is invalid.",
        "拒绝下载非白名单在线壁纸测试域名的资源。" => {
            "Refused a resource outside the whitelisted online test domain."
        }
        "在线壁纸图片大小发生变化：期望 {expected} 字节，实际 {actual} 字节。" => {
            "online wallpaper image size changed: expected {expected} bytes, got {actual} bytes."
        }
        "在线壁纸图片校验失败：下载内容与已审核原图不一致。" => {
            "online wallpaper image verification failed: the downloaded content does not match the approved original."
        }
        "无法连接在线壁纸图库：{error}" => {
            "Cannot reach the online wallpaper gallery: {error}"
        }
        "在线壁纸图库返回 HTTP {}" => "Online wallpaper library returned HTTP {}",
        "在线壁纸图片超过 64 MiB 上限。" => {
            "The online wallpaper image exceeds the 64 MiB limit."
        }
        "读取在线壁纸图片失败：{error}" => {
            "Failed to read the online wallpaper image: {error}"
        }
        "无法保存临时壁纸：{error}" => "Cannot save the temporary wallpaper: {error}",
        "无法解析壁纸：{error}" => "Cannot decode the wallpaper: {error}",
        "在线壁纸目录为空。" => "The online wallpaper catalog is empty.",
        "无法创建壁纸下载目录：{error}" => {
            "Cannot create the wallpaper download folder: {error}"
        }
        "无法创建壁纸文件：{error}" => "Cannot create the wallpaper file: {error}",
        "写入壁纸文件失败：{error}" => "Failed to write the wallpaper file: {error}",
        "下载目录中同名壁纸过多" => {
            "Too many wallpapers with the same name in the download folder"
        }
        "找不到可写配置目录" => "Cannot find a writable config folder",
        "会话文件没有父目录" => "Session file has no parent folder",
        "无法创建会话目录：{error}" => "Cannot create the session folder: {error}",
        "无法创建会话临时文件：{error}" => {
            "Cannot create the session temp file: {error}"
        }
        "写入会话失败：{error}" => "Failed to write the session: {error}",
        "提交会话失败：{error}" => "Failed to commit the session: {error}",
        "设置" => "Settings",
        "设置章节：{label}" => "Settings section: {label}",
        "有更改" => "Unsaved changes",
        "已应用" => "Applied",
        "展陈模式" => "Exhibition",
        "图片 · 展签 · 留白" => "Photo · label card · breathing room",
        "当前" => "Current",
        "极简模式" => "Minimal",
        "透明图片与同宽信息栏" => "Frameless photo with a matching rail",
        "观看模式" => "Viewing Mode",
        "切换只改变呈现，不改动原图。" => {
            "Switching only changes how photos are presented — originals are never touched."
        }
        "跟随图片动态取色" => "Dynamic color from the photo",
        "背景颜色自动流转" => "Ambient color drift",
        "提取当前图片的真实代表色" => "Pull real accent colors from the current photo",
        "缓慢过渡，不抢主体" => "Slow transitions that never compete with the photo",
        "墙面明度" => "Wall brightness",
        "环境光" => "Ambient Light",
        "显示图片信息" => "Show photo info",
        "显示色彩直方图" => "Show color histogram",
        "展签与细节" => "Label Card & Details",
        "在右侧保留玻璃展签" => "Keep the glass label card on the right",
        "显示真实的 RGB 分布" => "Plot the real RGB distribution",
        "展签留白" => "Label Spacing",
        "宽松" => "Relaxed",
        "后续接入" => "Coming later",
        "颗粒与暗角" => "Grain & Vignette",
        "保留轻颗粒" => "Keep a subtle grain",
        "极简模式自动隐藏上方控件" => "Auto-hide top controls in Minimal",
        "{seconds} 秒" => "{seconds} s",
        "上方控件" => "Top Controls",
        "自动隐藏上方控件" => "Auto-hide top controls",
        "闲置后收起顶部按钮、模式切换与拖动区域" => {
            "Hide the top buttons, mode switcher and drag area when idle"
        }
        "停留时长" => "Stay Visible",
        "鼠标移到照片上方时立即显示。" => {
            "Shows immediately when the pointer enters the top of the photo."
        }
        "上方控件将始终显示。" => "Top controls stay visible at all times.",
        "极简底栏跟随图片取色" => "Minimal rail color follows the photo",
        "极简底栏明度" => "Minimal rail brightness",
        "底栏与取色" => "Rail & Color",
        "底栏明度" => "Rail brightness",
        "底栏跟随图片取色" => "Rail color follows the photo",
        "使用当前图片的真实代表色" => "Use real accent colors from the current photo",
        "全部照片" => "All Photos",
        "当前列表正常切换" => "Browse the full current list",
        "只看收藏" => "Favorites Only",
        "仅显示与切换收藏" => "Show and browse favorites only",
        "收藏与筛选" => "Favorites & Filter",
        "{} 个可用 · {} 个失效 · 按 F 收藏" => {
            "{} available · {} missing · press F to favorite"
        }
        "还没有收藏 · 返回照片后按 F 或点击心形添加。" => {
            "No favorites yet · press F or click the heart on a photo to add one."
        }
        "已失效 · {parent}" => "Missing · {parent}",
        "另有 {} 个收藏" => "{} more favorites",
        "单次播放" => "Play Once",
        "到最后一张停止前进" => "Stop after the last photo",
        "循环播放" => "Loop",
        "到最后一张后回到第一张" => "Wrap around after the last photo",
        "幻灯片播放" => "Slideshow",
        "每张停留" => "Hold Each Photo",
        "播放方式" => "Playback",
        "F5 开始 · Esc 或双击退出" => "F5 to start · Esc or double-click to exit",
        "实际像素与方向" => "Actual Pixels & Orientation",
        "当前照片方向：{orientation}" => "Current orientation: {orientation}",
        "实际大小 100%" => "Actual Size 100%",
        "物理像素" => "Physical pixels",
        "顺时针旋转" => "Rotate",
        "水平 / 垂直翻转" => "Flip",
        "仅查看" => "View only",
        "只看收藏 / 收藏" => "Favorites / Favorite",
        "可切换" => "Toggle",
        "旋转与翻转仅影响本次查看，不改写原图。" => {
            "Rotation and flips affect this session only and never modify the original."
        }
        "AI 旁白" => "AI Narration",
        "规划 S6" => "Planned · S6",
        "只在被邀请时，" => "Only when invited,",
        "描述这张照片。" => "it describes this photo.",
        "本地模型与旁白尚未接入。" => {
            "Local models and narration aren't connected yet."
        }
        "当前不调用网络，也不会上传图片或生成文字。" => {
            "Nothing goes online, and no image is uploaded or text generated today."
        }
        "当前关闭 · 未接入模型" => "Off · no model connected",
        "默认离线 · 可关闭 · 原图不出本机" => {
            "Offline by default · optional · originals never leave this machine"
        }
        "旁白文风" => "Voice",
        "静观" => "Quiet observer",
        "冷幽默" => "Dry wit",
        "黑色幽默" => "Dark humor",
        "模型与版式约束确定后开放选择。" => {
            "Choices unlock once the model and layout constraints are settled."
        }
        "把描述放在照片之外" => "Keep words outside the photo",
        "不覆盖主体，不替画面抢注意力" => {
            "Never cover the subject or compete with the image"
        }
        "原则" => "Principles",
        "同一张图换一句不重看" => "One line per image, no repeats",
        "按图片缓存必要特征与旁白" => {
            "Cache the features and narration each photo needs"
        }
        "安静的文字像展签，" => "Quiet text, like a gallery label,",
        "只在目光离开照片时被读到。" => "is read only when the eye leaves the photo.",
        "生成方式与隐私" => "Generation & Privacy",
        "本地小模型" => "Local small model",
        "免费、离线 · 首次按需下载" => "Free · offline · on-demand",
        "云端 API" => "Cloud API",
        "自备 Key · 由用户主动开启" => "Bring your own key · opt-in only",
        "联网调用" => "Network access",
        "默认关闭" => "Off by default",
        "上传原图" => "Upload original",
        "不会发生" => "Never happens",
        "位置与相机信息" => "Location & camera data",
        "发送前移除" => "Stripped before sending",
        "云端密钥" => "Cloud API key",
        "只存本机" => "Stored locally only",
        "{}/{} 种图片 · {}" => "{}/{} image formats · {}",
        "防篡改守护中" => "Tamper protection on",
        "防篡改已暂停" => "Tamper protection paused",
        "已注册候选 · 当前默认 {}/{} 种" => {
            "Registered candidate · currently default for {}/{}"
        }
        "程序路径已变化，需要刷新" => "Program path changed — refresh needed",
        "尚未登记为 Windows 看图候选" => "Not yet registered as a Windows image viewer",
        "自动登记图片格式并接管每用户打开方式；受系统保护的格式也可直接打开。" => {
            "Registers image formats per user and takes over the Open action; Windows-protected formats still open directly."
        }
        "重新登记关联" => "Re-register",
        "设为默认看图" => "Make Default Viewer",
        "默认看图" => "Default Viewer",
        "暂停防篡改" => "Pause Protection",
        "恢复防篡改" => "Resume Protection",
        "最近文件" => "Recent Files",
        "{} 可用 · 最多 12 项" => "{} available · up to 12 items",
        "还没有打开记录 · 打开或拖入图片后会保存在这里。" => {
            "No history yet · photos you open or drop will appear here."
        }
        "清除最近记录" => "Clear Recent Files",
        "相册详情" => "Album Detail",
        "相册墙" => "Album Wall",
        "普通看图" => "Viewer",
        " · 最大化" => " · Maximized",
        "使用默认居中" => "Default centered",
        "上次会话" => "Last Session",
        "只存路径" => "Paths only",
        "当前列表" => "Current List",
        "{} 张" => "{} photos",
        "相册位置" => "Album Position",
        "第 {} 页{}" => "Page {}{}",
        " · 详情" => " · Detail",
        "未停在相册" => "Not on album",
        "自动" => "Auto",
        "窗口几何" => "Window Geometry",
        "按显示器校验" => "Validated per display",
        "启动时恢复 · 命令行或“打开方式”的文件优先" => {
            "Restored at launch · files from the command line or Open With take priority"
        }
        "本机数据" => "Local Data",
        "收藏" => "Favorites",
        "{} 可用" => "{} available",
        "{} 失效" => "{} missing",
        "会话文件" => "Session file",
        "原子写入" => "Atomic writes",
        "收藏文件" => "Favorites file",
        "稳定路径" => "Stable paths",
        "偏好" => "Preferences",
        "版本 1" => "Version 1",
        "清理失效收藏" => "Clean Up Missing Favorites",
        "配置位于 %APPDATA%\\STILL · 仅保存本机数据" => {
            "Config lives in %APPDATA%\\STILL · local data only"
        }
        "关于项目" => "About the Project",
        "版本 1.0" => "Version 1.0",
        "关于作者" => "About the Author",
        "作者" => "Author",
        "微信收款码占位，等待替换" => "WeChat payment QR placeholder — to be replaced",
        "支付宝收款码占位，等待替换" => {
            "Alipay payment QR placeholder — to be replaced"
        }
        "二维码占位" => "QR placeholder",
        "等待替换" => "To be replaced",
        "默认格式" => "Default Format",
        "默认" => "Default",
        "每次导出仍可单独调整格式、质量与尺寸。" => {
            "Each export can still adjust format, quality and size."
        }
        "原始" => "Original",
        "无损 RGBA · 保留透明" => "Lossless RGBA · keeps transparency",
        "体积优先" => "Smaller files",
        "有损 RGB · 无损透明" => "Lossy RGB · lossless alpha",
        "保持原始尺寸" => "Keep original size",
        "长边不超过 {} px" => "Long edge at most {} px",
        "压缩与尺寸" => "Compression & Size",
        "默认质量" => "Default Quality",
        "长边上限" => "Long-edge Limit",
        "默认当前照片" => "Default: Current Photo",
        "打开时只选中眼前这一张" => "Only the photo in view is selected",
        "默认当前列表" => "Default: Whole List",
        "为列表中的每一张各存一份" => "Saves a copy of every photo in the list",
        "副本写入当前旋转与翻转" => "Bake rotation and flips into copies",
        "导出范围与方向" => "Scope & Orientation",
        "写入当前查看方向" => "Use the current view orientation",
        "当前照片的旋转与翻转写入副本" => {
            "The photo's current rotation and flips are written into the copy"
        }
        "始终另存新文件，不覆盖原图。" => {
            "Always saves new files — originals are never overwritten."
        }
        "此刻，静帧。" => "This moment, still.",
        "托盘显示引言" => "Show tray epigraph",
        "托盘显示操作按钮" => "Show tray controls",
        "托盘显示收藏标记" => "Show favorite markers",
        "托盘主体感知裁切" => "Subject-aware crop",
        "托盘当前缩略图自动居中" => "Center the active thumbnail",
        "托盘显示上一张与下一张" => "Show previous & next",
        "实时预览" => "Live Preview",
        "尺寸与间距即时预览 · 主体裁切应用后更新" => {
            "Size and spacing preview instantly · crop updates after Apply"
        }
        "缩略图草稿即时生效 · 墙色在应用后更新" => {
            "Thumbnail draft applies live · wall colors update after Apply"
        }
        "真实缩略图 · 草稿即时生效" => "Real thumbnails · draft applies live",
        "当前筛选没有可展示的缩略图" => {
            "No thumbnails to show with the current filter"
        }
        "恢复缩略图托盘默认设置" => "Reset thumbnail tray preferences",
        "托盘内容" => "Tray Contents",
        "显示引言" => "Show epigraph",
        "保留「此刻，静帧。」与小型字标" => {
            "Keep the “This moment, still.” line and the small wordmark"
        }
        "显示操作按钮" => "Show controls",
        "打开图片；展陈含缩放滑块，前后切换可单独控制" => {
            "Open button; Exhibition also shows the zoom slider, prev/next can be toggled separately"
        }
        "显示收藏标记" => "Show favorite markers",
        "在已收藏缩略图右上角点亮小心形" => {
            "A small heart lights up on favorited thumbnails"
        }
        "缩略图尺寸" => "Thumbnail Size",
        "缩略图图片间距" => "Thumbnail Spacing",
        "墙面色彩饱和度" => "Wall Saturation",
        "墙面亮度" => "Wall Brightness",
        "墙面杂色强度" => "Wall Grain",
        "墙面玻璃质感" => "Wall Glass",
        "尺寸与外观" => "Size & Look",
        "展陈／极简" => "Exhibition / Minimal",
        "小 · {TRAY_THUMBNAIL_MIN_PX} px" => "Small · {TRAY_THUMBNAIL_MIN_PX} px",
        "大 · {TRAY_THUMBNAIL_MAX_PX} px" => "Large · {TRAY_THUMBNAIL_MAX_PX} px",
        "图片间距" => "Spacing",
        "紧凑 · {TRAY_GAP_MIN_PX} px" => "Tight · {TRAY_GAP_MIN_PX} px",
        "宽松 · {TRAY_GAP_MAX_PX} px" => "Airy · {TRAY_GAP_MAX_PX} px",
        "主体感知裁切" => "Subject-aware crop",
        "用局部对比、肤色与饱和度保留主体，平淡画面回退居中" => {
            "Keeps the subject using local contrast, skin tones and saturation; falls back to center on flat scenes"
        }
        "当前缩略图自动居中" => "Center Active Thumbnail",
        "多图时只移动托盘窗口，展陈页面保持不动" => {
            "Moves only the tray window as you browse; the Exhibition stage stays still"
        }
        "显示上一张与下一张" => "Show Prev & Next",
        "独立于打开按钮；窄栏空间不足时优先保留缩略图" => {
            "Independent of Open; on narrow rails thumbnails keep priority"
        }
        "墙色细节" => "Wall Color Details",
        "应用后写入" => "Saved on Apply",
        "色彩饱和度" => "Saturation",
        "克制 · 40%" => "Restrained · 40%",
        "浓郁 · 160%" => "Rich · 160%",
        "亮度" => "Brightness",
        "暗 · 28%" => "Dark · 28%",
        "亮 · 78%" => "Bright · 78%",
        "杂色" => "Grain",
        "干净 · 0%" => "Clean · 0%",
        "粗粝 · 80%" => "Coarse · 80%",
        "玻璃" => "Glass",
        "素面 · 0%" => "Plain · 0%",
        "通透 · 150%" => "Clear · 150%",
        "still_core 解码失败：{status}" => "still_core decode failed: {status}",
        "电脑端 · 16:9" => "Desktop · 16:9",
        "手机端 · 9:19.5" => "Phone · 9:19.5",
        "未命名壁纸" => "Untitled Wallpaper",
        "本地收录 · 开发者上传" => "Local collection · developer upload",
        "next_id 非法" => "Invalid next_id",
        "壁纸记录缺少 id" => "Wallpaper record is missing an id",
        "壁纸 id 非法" => "Invalid wallpaper id",
        "壁纸记录缺少存储名" => "Wallpaper record is missing its stored name",
        "壁纸记录缺少原文件名" => "Wallpaper record is missing its original filename",
        "壁纸记录字段过多" => "Wallpaper record has too many fields",
        "壁纸记录 id 或文件名非法" => "Invalid wallpaper record id or filename",
        "清单包含未知字段" => "Manifest contains an unknown field",
        "壁纸清单版本不受支持" => "Unsupported wallpaper manifest version",
        "上传壁纸数量超过上限" => "Uploaded wallpaper count exceeds the limit",
        "无法创建壁纸库目录：{error}" => {
            "Cannot create the wallpaper library folder: {error}"
        }
        "无法创建壁纸清单临时文件：{error}" => {
            "Cannot create the wallpaper manifest temp file: {error}"
        }
        "无法写入壁纸清单：{error}" => "Cannot write the wallpaper manifest: {error}",
        "无法提交壁纸清单：{error}" => "Cannot commit the wallpaper manifest: {error}",
        "开发者壁纸库最多保存 {MAX_UPLOADED_WALLPAPERS} 张" => {
            "The developer wallpaper library holds at most {MAX_UPLOADED_WALLPAPERS} wallpapers"
        }
        "文件名不是有效的 Unicode 文本" => "The filename is not valid Unicode text",
        "文件扩展名不受支持" => "Unsupported file extension",
        "无法创建壁纸原图目录：{error}" => {
            "Cannot create the wallpaper originals folder: {error}"
        }
        "无法创建壁纸原图文件：{error}" => {
            "Cannot create the wallpaper original file: {error}"
        }
        "复制壁纸原图失败：{error}" => "Failed to copy the wallpaper original: {error}",
        "无法从图片生成桌面壁纸预览" => {
            "Cannot build a desktop wallpaper preview from this image"
        }
        "无法从图片生成超宽壁纸预览" => {
            "Cannot build an ultrawide wallpaper preview from this image"
        }
        "无法从图片生成竖屏壁纸预览" => {
            "Cannot build a phone wallpaper preview from this image"
        }
        "查看{label}" => "View {label}",
        "选择{}壁纸比例" => "Choose {} wallpaper ratio",
        "选择{}手机壁纸类目" => "Choose the {} phone wallpaper category",
        "静帧 STILL 壁纸" => "STILL Wallpaper",
        "电脑壁纸" => "Desktop",
        "手机壁纸" => "Phone",
        "本期精选" => "Featured",
        "山海之间" => "Between Mountain and Sea",
        "山野辑 · 本期精选" => "Mountain & Field · Featured",
        "山野辑 · 全部壁纸" => "Mountain & Field · All Wallpapers",
        "山雾还没有散，潮声已经从远处传来。收好这一组关于山、水、树林与光的画面。" => {
            "The mist has not lifted yet, and the tide is already sounding in the distance. Keep this small collection of mountains, water, woodland and light."
        }
        "山雾、潮声、树林与光，都在这里。中央是正在看的主图，左右两侧依次退后，可以循环切换。" => {
            "Mist, tides, woodland and light all meet here. The current wallpaper stands in the centre while the cards behind it recede to either side and cycle around."
        }
        "飞檐、宫墙与旧日光影，收好这一组关于古意与匠心的画面。" => {
            "Eaves, palace walls and old sunlight: a collection of classical grace and craftsmanship."
        }
        "枝叶与花形在画面里生长，收好这一组关于线条、色彩与生机的画面。" => {
            "Leaves and blossoms grow across the frame: a collection of lines, colour and living form."
        }
        "留一片空白给目光停驻，收好这一组安静、克制而松弛的画面。" => {
            "Leave room for the eye to rest: a quiet, restrained and unhurried collection."
        }
        "街巷、身影与日常片刻，收好这一组关于人间烟火与记忆的画面。" => {
            "Streets, figures and everyday moments: a collection of ordinary life and memory."
        }
        "山野辑 · {} · {} 张 · 第 {} / {} 页" => {
            "Mountain & Field · {} · {} images · page {} / {}"
        }
        "山野辑 · {} · {} 张" => "Mountain & Field · {} · {} images",
        "{} · 手机壁纸 · 在线壁纸" => "{} · Phone Wallpaper · online wallpaper",
        "← 本地壁纸" => "← Local Wallpapers",
        "山野辑 · 五类手机壁纸 · {} 张" => {
            "Mountain & Field · Five Phone Wallpaper Collections · {}"
        }
        "五类画面，五种心境。选一张分类封面，进入属于那一类的图片环绕。" => {
            "Five kinds of imagery, five moods. Choose a category cover to enter its circular image viewer."
        }
        "{} 类 · {} 张" => "{} collections · {} images",
        "打开{}壁纸环绕。{} 张。" => "Open the {} circular wallpaper viewer. {} images.",
        "{} 张 · 手机壁纸" => "{} images · Phone Wallpaper",
        "正在准备五类封面…" => "Preparing the five category covers…",
        "山野辑 · 五类电脑壁纸 · {} 张" => {
            "Mountain & Field · Five Desktop Wallpaper Collections · {}"
        }
        "五类画面，五种心境。选一张 16:9 分类封面，进入属于那一类的宽幅图片环绕。" => {
            "Five kinds of imagery, five moods. Choose a 16:9 category cover to enter its widescreen circular viewer."
        }
        "打开{}电脑壁纸环绕。{} 张。" => {
            "Open the {} desktop wallpaper circular viewer. {} images."
        }
        "云朵、星光与童话色彩相遇，收好这一组轻盈、梦幻而温暖的画面。" => {
            "Clouds, starlight and storybook colours meet in a light, dreamy and warm collection."
        }
        "无法从图片生成电脑壁纸预览" => {
            "Cannot build a desktop wallpaper preview from this image"
        }
        "{} 幅 · {} PX" => "{} frames · {} PX",
        "打开在线手机壁纸" => "Open online phone wallpapers",
        "在线手机壁纸 · {} 张" => "Online phone wallpapers · {}",
        "返回山海之间本地壁纸" => {
            "Return to the Between Mountain and Sea local wallpapers"
        }
        "← 返回山海之间" => "← Back to Between Mountain and Sea",
        "本期精选从网络收集、筛选精美图片；如有侵权，请联系删除。" => {
            "Featured collects and curates fine images from the web; please contact us for removal if any content infringes your rights."
        }
        "在线壁纸图库 · 当前展示作者上传的已审核图片；原图读取与下载时校验大小和 SHA-256，手机端画廊使用在线预览图。原作版权归原作者所有，公开托管不等于放弃权利。" => {
            "Online wallpaper gallery · shows reviewed images uploaded by the author; originals are checked against their size and SHA-256 when read or downloaded, while the phone gallery uses online previews. Copyright stays with the original creator; public hosting does not waive their rights."
        }
        "电脑端 · {}" => "Desktop · {}",
        "手机端 · {} · {} 张" => "Phone · {} · {} images",
        "正在导入…" => "Importing…",
        "＋ 上传壁纸" => "+ Upload Wallpaper",
        "正在上传本地壁纸" => "Uploading local wallpapers",
        "上传本地壁纸" => "Upload Local Wallpapers",
        "正在连接在线壁纸图库…" => "Connecting to the online wallpaper gallery…",
        "读取已审核原图并校验 SHA-256；首次预览需要一点时间。" => {
            "Reading approved originals and verifying SHA-256; the first preview may take a moment."
        }
        "正在读取已审核目录的手机壁纸缩略图；打开详情后会校验原始图片。" => {
            "Loading phone wallpaper thumbnails from the reviewed catalog; the original is verified when its details open."
        }
        "在线壁纸图库暂时无法访问" => {
            "The online wallpaper gallery is unavailable right now"
        }
        "自托管图库暂时没有可显示的壁纸" => {
            "The self-hosted gallery has no wallpapers to show yet"
        }
        "没有成功读取到可显示的壁纸；可以检查在线壁纸外链后重试。" => {
            "No wallpaper could be loaded for display; check the online wallpaper link and try again."
        }
        "本地壁纸尚未准备" => "Local wallpapers aren't ready yet",
        "当前没有可显示的本地壁纸。" => "There are no local wallpapers to show.",
        "重试连接在线壁纸图库" => "Retry connection to the online wallpaper gallery",
        "重新连接" => "Reconnect",
        "{} · {} · {}×{} · {} · 在线壁纸" => "{} · {} · {}×{} · {} · online wallpaper",
        "{} · {}×{} · {} · {} · 在线壁纸" => "{} · {}×{} · {} · {} · online wallpaper",
        "打开在线壁纸详情：{title}。{caption}" => {
            "Open online wallpaper details: {title}. {caption}"
        }
        "打开壁纸细览：{title}。{caption}" => "Open wallpaper preview: {title}. {caption}",
        "上一页壁纸" => "Previous wallpapers page",
        "下一页壁纸" => "Next wallpapers page",
        "静帧 STILL 在线壁纸详情" => "STILL online wallpaper details",
        "在线壁纸 · {}" => "Online · {}",
        "手机壁纸 · {} · {}" => "Phone Wallpaper · {} · {}",
        "已移除" => "Removed",
        "返回在线壁纸" => "Back to the online wallpaper",
        "作者 {} · 年代 {} · {}×{} · {} · {} · 在线壁纸" => {
            "Artist {} · {} · {}×{} · {} · {} · online wallpaper"
        }
        "已审核自托管目录 · 下载时校验 SHA-256 · 不写入本地壁纸库" => {
            "Reviewed self-hosted catalog · SHA-256 verified on download · never added to the local library"
        }
        "版权归原作者所有 · 仅提供托管" => {
            "Copyright belongs to the original creator · online only provides hosting"
        }
        "正在下载壁纸原图：{}" => "Downloading the wallpaper original: {}",
        "再次下载壁纸原图：{}" => "Download the wallpaper original again: {}",
        "重试下载壁纸原图：{}" => "Retry downloading the wallpaper original: {}",
        "下载壁纸原图：{}" => "Download the wallpaper original: {}",
        "正在载入在线壁纸原图…" => "Loading the online wallpaper original…",
        "正在读取壁纸原始图片并校验大小与 SHA-256；仅保留当前详情所需内容。" => {
            "Reading and verifying the wallpaper original's size and SHA-256; only what this detail view needs is kept."
        }
        "壁纸原图暂时无法载入" => "The wallpaper original can't be loaded right now",
        "壁纸详情暂不可用" => "Wallpaper details are unavailable right now",
        "当前没有可显示的壁纸，可以返回后重试。" => {
            "No wallpaper to show right now — go back and try again."
        }
        "重试载入在线壁纸原图" => "Retry loading the online wallpaper original",
        "重新载入" => "Reload",
        "静帧 STILL 壁纸环绕细览" => "STILL wallpaper carousel preview",
        "返回壁纸画廊" => "Back to Wallpaper Gallery",
        "把壁纸「{}」移到中央" => "Bring wallpaper “{}” to the center",
        "正在选择下载文件夹：{}" => "Choosing a download folder: {}",
        "再次下载壁纸：{}" => "Download wallpaper again: {}",
        "重试下载壁纸：{}" => "Retry wallpaper download: {}",
        "下载壁纸：{}" => "Download wallpaper: {}",
        "细节源路径包含无法编码为 UTF-8 的字符" => {
            "The detail source path contains characters that cannot be encoded as UTF-8"
        }
        "细节源路径包含 NUL" => "The detail source path contains NUL",
        "默认视口代理解码失败：{status}" => {
            "Default viewport proxy decode failed: {status}"
        }
        "默认视口代理像素长度异常" => "Unexpected default viewport proxy pixel length",
        "完整原像素细节源解码失败：{status}（不会用降采样代理代替原图）" => {
            "Full-resolution detail decode failed: {status} (no downsampled proxy will be substituted)"
        }
        "细节源像素长度异常" => "Unexpected detail source pixel length",
        "细节源不是完整原像素：得到 {width}×{height}，应为 {}×{}；拒绝使用缩小的代理" => {
            "Detail source is not full resolution: got {width}×{height}, expected {}×{}; refusing to use a reduced proxy"
        }
        "细节源视图无效：{error}" => "Invalid detail source view: {error}",
        "视口 Mitchell 重采样失败：{error}" => {
            "Viewport Mitchell resampling failed: {error}"
        }
        "查看方向输出尺寸不一致" => {
            "View orientation produced inconsistent output dimensions"
        }
        "林间秘境" => "Woodland Haven",
        "自然之美" => "Natural Beauty",
        "形色之间" => "Form & Color",
        "建筑之诗" => "Poetry of Architecture",
        "星夜漫游" => "Starlit Wander",
        "静水。" => "Still Water.",
        "蓝调时刻。" => "Blue Hour.",
        "林间静谧。" => "Forest Hush.",
        "湖面如镜。" => "Mirror Lake.",
        "夜色绽放。" => "Night in Bloom.",
        "色彩流动。" => "Flowing Color.",
        "雾还没醒" => "Mist Asleep",
        "雾气贴着湖面，木屋还亮着一盏灯。" => {
            "Mist hugs the lake; one lamp still glows in the cabin."
        }
        "潮汐之间" => "Between Tides",
        "缓慢的潮水，把一天的光慢慢带走。" => {
            "Slow tides carry the day's light away."
        }
        "走入绿色" => "Into the Green",
        "阳光穿过林梢，在脚下留下细碎的光。" => {
            "Sunlight slips through the canopy, scattering light at your feet."
        }
        "光的形状" => "Shapes of Light",
        "玻璃和线条，把天空切成安静的几何。" => {
            "Glass and lines cut the sky into quiet geometry."
        }
        "夜色绽放" => "Night in Bloom",
        "银河越过山脊，夜色在雪线之上慢慢展开。" => {
            "The Milky Way crosses the ridge; night unfolds above the snowline."
        }
        "色彩流动" => "Flowing Color",
        "蓝与橙在墨色里相遇，颜色像水一样流动。" => {
            "Blue meets orange in ink-dark space, colors flowing like water."
        }
        "源文件已移动或删除，当前保留预览" => {
            "The source file was moved or deleted; showing the preview instead"
        }
        "一款融合美学与性能的本地看图软件。" => {
            "A local photo viewer where aesthetics meet performance."
        }
        "我们希望，看图不只是打开一张图片，更是一段安静、流畅、赏心悦目的体验。从界面、动效到解码与呈现，每一个细节都围绕同一个目标：" => {
            "We believe viewing a photo is more than opening a file — it should be a quiet, fluid, quietly delightful experience. From interface and motion to decoding and rendering, every detail serves one goal:"
        }
        "让美看得见，也让速度感受得到。" => {
            "making beauty visible — and speed something you can feel."
        }
        "旧时尘与土" => "Old Dust & Earth",
        "静帧 STILL 由我一人独立设计与开发，本项目完全免费。" => {
            "STILL is designed and built by one person, and it is completely free."
        }
        "一个人开发不易，如果你喜欢它，还请多多支持。也欢迎关注我的 B 站，把静帧分享给更多喜欢看图的人。" => {
            "Building it solo isn't easy — if you enjoy STILL, your support means a lot. Follow me on Bilibili and share STILL with more people who love looking at photos."
        }
        "请作者喝一杯奶茶" => "Buy the author a milk tea",
        "联系方式" => "Contact",
        "微信：tianyu-game" => "WeChat: tianyu-game",
        "邮箱：617280952@qq.com" => "Email: 617280952@qq.com",
        "图片收集于网络，如有侵权请联系删除" => {
            "Images are collected from the internet. If this infringes your rights, please contact us for removal."
        }
        "微信收款码" => "WeChat QR",
        "支付宝收款码" => "Alipay QR",
        "界面语言" => "Interface Language",
        "选择界面显示语言；点击应用后立即切换，并在下次启动时保持。" => {
            "Choose the interface language. It switches as soon as you click Apply and is remembered on the next launch."
        }
        "展陈与外观" => "Exhibition & Appearance",
        "看图体验" => "Viewing",
        "缩略图托盘" => "Thumbnail Tray",
        "系统与存储" => "System & Storage",
        "导出与分享" => "Export & Share",
        "关于" => "About",
        "等待第一张照片" => "Waiting for your first photograph",
        "从一张照片开始" => "Begin with one photograph",
        "或将照片、文件夹拖到这里" => "or drop photos and folders here",
        "JPEG · PNG · WEBP · HEIC · RAW · PSD · SVG · 更多格式" => {
            "JPEG · PNG · WEBP · HEIC · RAW · PSD · SVG · AND MANY MORE"
        }
        "展签 · 等待中" => "LABEL · STANDING BY",
        "尚未打开照片" => "No photo yet",
        "打开后，这里会显示真实尺寸、色彩、文件与位置信息。" => {
            "Once opened, real size, colour, file and location details appear here."
        }
        "ALWAYS LOCAL · 始终本地" => "ALWAYS LOCAL · ON THIS DEVICE",
        "本地解码" => "Local decode",
        "原图只读" => "Read-only",
        "不上传" => "No upload",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_keys_round_trip_and_unknown_values_fall_back() {
        assert_eq!(
            Language::from_key(Language::ZhCn.key()),
            Some(Language::ZhCn)
        );
        assert_eq!(Language::from_key(Language::En.key()), Some(Language::En));
        assert_eq!(Language::from_key("fr-fr"), None);
        assert_eq!(Language::from_key(""), None);
        assert_eq!(Language::default(), Language::ZhCn);
        assert_eq!(Language::En.native_name(), "English");
        assert_eq!(Language::ZhCn.native_name(), "简体中文");
    }

    #[test]
    fn chinese_returns_source_text_and_english_looks_up_translation() {
        assert_eq!(text_for(Language::ZhCn, "取消"), "取消");
        assert_eq!(text_for(Language::En, "取消"), "Cancel");
        assert_eq!(text_for(Language::En, "应用"), "Apply");
        // 未收录的词条回退原文，不能 panic 或返回空串。
        assert_eq!(text_for(Language::En, "未收录词条"), "未收录词条");
    }

    #[test]
    fn templates_substitute_named_placeholders_and_keep_unknown_ones() {
        let three = 3usize;
        let title = "Album";
        let args: Vec<(&str, &dyn Display)> = vec![("count", &three), ("title", &title)];
        assert_eq!(
            fill_template("共 {count} 张 · {title}", &args),
            "共 3 张 · Album"
        );
        assert_eq!(fill_template("A {missing} B", &args), "A {missing} B");
        assert_eq!(fill_template("no placeholders", &args), "no placeholders");
        let p_args: Vec<(&str, &dyn Display)> = vec![("", &three), ("", &title)];
        assert_eq!(fill_template("共 {} 张 · {}", &p_args), "共 3 张 · Album");
        assert_eq!(fill_template("{}", &p_args), "3");
    }
}
