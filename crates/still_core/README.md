# still_core

静帧 STILL 的 Rust 图片内核，也是正式 `app_gpui` 的本地解码依赖。普通看图首屏仍只走 GPUI Base；`still_core` 在启动时解码内置 JPEG，在用户选择本地文件后按目标框探测并解码。

## 当前能力

`still_core` **0.16.0**、C ABI **v1**、能力集合 **2047**。`STILL_CORE_CAPABILITY_EXTENDED_FORMATS` 对应 AVIF／HEIC／JPEG XL／PSD／SVG／相机 RAW，`STILL_CORE_CAPABILITY_JPEG2000` 对应 JP2/J2K，bit7 `COLOR_MANAGEMENT` 表示解码后、缩放前的 ICC／CICP 到 sRGB 管理，bit8 `FULL_RES_DETAIL` 表示按原始显示宽高解码完整细节源供放大视口裁切，bit9 `MOTION_PHOTO` 表示纯 Rust 识别 Motion Photo／Live Photo 并无损提取动态视频，bit10 `HDR_TO_SDR` 表示增益图／浮点 HDR 解码后的 SDR 色调映射。旧 ABI 结构、格式编号 1–7 不变；格式编号为 AVIF=8、HEIF=9、JXL=10、PSD=11、SVG=12、RAW=13、JPEG 2000=14（界面短标签 JP2K）、Radiance HDR=15、OpenEXR=16。

| 格式 | 探测 | 目标框像素输出 | 范围 |
| --- | --- | --- | --- |
| JPEG | 自写头解析 + EXIF 方向 | zune-jpeg reduced-IDCT；APP2 ICC 后、fast_image_resize 前转 sRGB | 8位 SDR；ICC／Gray 转换、alpha保持 |
| PNG | IHDR、方向、ICC／cICP 事实 | png 逐行／隔行解码；iCCP，或优先的 cICP，在缩放前转 sRGB | 8位 SDR；常见 RGB primaries／transfer、Gray ICC |
| WebP | RIFF／VP8 头、ICCP | webpx／静态 libwebp 目标尺寸解码后按 ICC 转 sRGB | 静态首帧；目标帧精度边界 |
| GIF | 逻辑屏幕与调色板 | gif 首帧 + 索引色面积缩尺 | 静态首帧，不变 |
| BMP／TIFF／QOI | 对应成熟解析；BMP V5 `MBED`、TIFF tag34675 | image 0.25.10 解码，嵌入 ICC 在缩放前转 sRGB；QOI 无配置 | 静态首帧；BMP外部LINK不读 |
| AVIF | heifer 容器 reader，最终显示尺寸与位深 | 普通图直接输出 sRGB RGBA8；ISO 21496-1／Apple 增益图先还原线性 HDR 再软肩映射到 SDR；PQ／HLG 仍由 heifer 转到 sRGB | 主静图，含 alpha；增益图不再只显示基础图 |
| HEIC／HEIF | heifer reader，区分容器种类 | 普通图直接输出 sRGB RGBA8；iPhone 等 HDR 增益图或 PQ／HLG 走 HDR 合成后 tone-map；clap／irot／imir 只应用一次 | 主静图；不播放序列 |
| JPEG XL | jxl-oxide 图像头 | sRGB 浮点帧 → RGBA8，再统一缩放 | 第一帧；RGB／RGBA／灰度；CMYK 暂不支持 |
| PSD | `8BPS` 8 位、3 通道 RGB／4 通道 RGBA 头 | `zune-psd 0.5.1` 只读尾部 RLE 合成图；未压缩 RGB 有界三平面展开；resource1039 ICC 轻量扫描后、缩放前转 sRGB | 合成图，不编辑图层；不支持 ZIP／CMYK／16 位 |
| SVG | usvg 实际尺寸／viewBox | usvg + resvg + tiny-skia 直接栅格化到目标尺寸 | 静态文本、形状、渐变；外链资源沿用 usvg 安全默认 |
| 相机 RAW | flashraw 归一化元数据，方向换算为显示宽高 | flashraw RGBA8：白平衡、去马赛克、高光、ICC；自带取消令牌 | FlashRaw 支持范围内；实际回归为合成 RGGB DNG |
| JPEG 2000 | `hayro-jpeg2000::Image::new`，识别 JP2 signature/ftyp/jp2c 与原始 J2K SOC/SIZ | 纯 Rust 小波／EBCOT／颜色空间；RGB／Gray ICC 取出原始分量后交统一 moxcms，CMYK／Lab 用 hayro 集成；按目标框降低分辨率级别 | JP2／J2K/J2C 主静帧；hayro-jpeg2000 0.6.0，MIT OR Apache-2.0 |
| Radiance HDR | `#?RADIANCE` 签名，image 0.25.10 的 `hdr` 解码器 | RGBE／RLE 解码为线性 RGB32F，再按 hue-preserving soft shoulder 压到 SDR 并编码 sRGB RGBA8 | `.hdr` 静态单图；不冒充最终 HDR 显示器输出 |
| OpenEXR | `76 2f 31 01` 魔数，image 0.25.10 `exr`→纯 Rust `exr 1.74.3`（BSD-3-Clause） | 首个非 deep RGB／RGBA 图层的 half／float 像素提升为 RGB(A)32F；柔和高光肩映射后 sRGB RGBA8，RGBA alpha 单独保留 | 不读附加层／深层数据；按线性 Rec.709／sRGB 工作色度解释，ACEScg 等任意 EXR 色度尚未转换 |
| 动态照片容器 | MIT `livmo-core`（vendored，纯 Rust）；Google v1／MicroVideo／MotionPhotoOffset、Samsung、Huawei／Honor、vivo／iQOO、Apple JPEG／HEIC＋MOV 配对 | 静帧仍走原解码器；`extract_motion_photo_video` 把内嵌 MP4 或配对 MOV 无损重封装为独立 MP4，视频不重编码 | 只做识别、事实和提取 API；不含播放解码器，不链接 FFmpeg／GStreamer；`.livp` ZIP 与分片 MP4 未接入 |

统一颜色变换使用 `moxcms 0.8.2`（BSD-3-Clause OR Apache-2.0）；解码扩展依赖保持宽松许可：heifer、jxl-oxide、flashraw、hayro-jpeg2000 为 MIT OR Apache-2.0；zune-psd 为 MIT OR Apache-2.0 OR Zlib；usvg／resvg 为 Apache-2.0 OR MIT；tiny-skia 为 BSD-3-Clause。没有采用 LGPL 的 quickraw，也没有把 OpenJPEG C、CMake、nasm、vcpkg、libaom 或 libheif 原生 SDK 带进产品依赖。

**显式副本编码：** `StillCoreExportOptions`／`encode_export_rgba` 是用户明确另存副本时使用的 Rust API，不参与启动与普通查看。输入为解码后已定向的 sRGB RGBA8；`max_edge` 按长边用 Mitchell 等比缩小，JPEG 以 `quality` 有损编码并将 alpha 按暖白纸底合成 RGB，WebP 经 `webpx` 的 libwebp 编码为有损 RGB／无损 alpha，PNG 输出无损 RGBA。编码只返回完整字节缓冲，不接触源文件；由应用写临时件并原子提交到全新路径。该能力不改变 C ABI 或旧格式编号。

## 边界与安全

- **动态照片播放不在核心里：** `still_core` 只负责平台无关的识别、事实读取与无损封装提取；自动播放由 `app_gpui` 的 `motion_playback` 跨平台控制器＋Windows Media Foundation 后端承担（非 Windows 目前明确返回后端未接入）。核心不链接 FFmpeg／GStreamer，也不依赖系统播放 API。
- **HDR 的当前输出边界：** AVIF／HEIC 的 Apple／ISO 增益图只有在 `read_gain_map_with_options` 确认真实增益图时才进入较重的线性浮点路径；无增益图的普通 SDR 仍走原 8 位快路，损坏增益图回退 SDR 基础图。PQ／HLG AVIF／HEIC 由 heifer 直接映射到 SDR。Radiance／OpenEXR 先保留完整 RGB(A)32F 再映射，不能先 `to_rgba8()` 截白。当前结果仍为 sRGB RGBA8，Windows 最终表面也仍是 BGR8；没有 HDR10／scRGB 交换链、peak brightness、EDR 元数据，也没有 JPEG UltraHDR／HDR PNG／HDR JXL 增益图路径。
- 路径和字节入口共用每个格式的探测与解码；新增格式都经 `render_fit_rgba_controlled` / `render_fit_rgba_encoded_controlled` 的统一预算、取消、方向、缩放和错误码。
- 默认压缩输入上限 512 MiB、解码／中间 RGBA 预算 128 MiB、输出上限 128 MiB；调用方可传更紧预算。HDR 以同一 RGBA8 像素数预算准入门槛，但内部线性浮点中间态是 3 或 4 个 f32／像素，峰值会高于 RGBA8；24.5MP 的 Apple 样本会短暂持有数百 MB 的浮点中间态。heifer 与 FlashRaw 在库内再限制输出像素／资源；SVG 无整幅中间栅格，直接受目标输出预算。超大未压缩 BMP、QOI、经典 TIFF strip 与部分 PNG／PSD 可在超预算时逐行流式产生小预览。
- 超过 64 MiB 或超预算的 JPEG 走 vendored 纯 Rust SIMD `libjpeg-turbo-rs 0.10.2`（MIT OR Apache-2.0；同 LightningView 的 DCT 缩放大图方案）：按目标选 1/8…7/8 DCT 缩放输出 RGBA、原生细节目标用 1/1 完整解码，再经 zune 仅扫描头部取得的 ICC 走统一 `moxcms` 色彩管理与 Mitchell 采样；该库拒绝某文件时回退 zune（zune 宽高上限已放到 65535，大文件用 `BufReader<File>`）。普通小 JPEG 保持原 zune 路径；不再有 WIC／Windows COM 依赖。
- 超大经典无压缩 chunky 8 bit 灰度／RGB／RGBA strip TIFF（无 ICC）可直接从磁盘逐行读取原像素，再交给 `StreamingAreaResizer` 产生目标显示帧；支持单 strip 与每行一 strip，不分配整幅中间 RGB／RGBA。
- 适配缩图的 `resize_rgba` 使用显式Mitchell-Netravali双三次（SIMD；应用启用rayon时多线程），比Lanczos3／Catmull-Rom减少高反差皮肤／嘴唇边缘的锐化型过冲；不改变原始颜色数值、ICC或alpha语义。
- 放大专用 `still_core_render_detail_rgba` 与首屏／适配帧预算分开：目标严格等于探测到的原始显示宽高，绝不缩成代理。`STILL_CORE_DETAIL_MAX_DECODED_BYTES = 768MiB` 只是基础下限，实际预算会扩展为 `max(768MiB, 原始 RGBA 字节数)`；例如 132,778×5,000 需约 2.47GiB、22,000×22,000 需约 1.80GiB，均按原像素分配并解码，不再被 768MiB 拒绝。物理内存不足才返回错误，应用不得用缩小图冒充原生细节。该入口只应在首次放大当前图的后台任务调用，普通启动不建立细节源。
- 取消、像素预算、解码失败、缩放失败分别保持既有 -11、-7、-8、-9；FFI 以 `catch_unwind` 隔离 panic，返回缓冲只由 `still_core_raster_free` 释放。正式 `app_gpui` 的 release 必须保持 `panic="unwind"`，否则第三方库 panic 会绕过 FFI 守卫令整个进程 fast-fail（2026-12-25 PSD 真机回归）。
- 大尺寸 HEIC／AVIF 会先形成显示 RGBA，再经 fast_image_resize；大量 RAW 的完整显影也属于重型后台工作。它们不会进入普通启动路径。
- 通用 ICC／CICP 在 RGBA8 量化后、缩放前应用：moxcms 相对色度，RGB/RGBA 与 Gray/GrayAlpha 分开处理，alpha逐像素原值恢复；profile上限4MiB，坏／不支持配置回退，每16384像素检查取消。只对结构完整的矩阵／TRC sRGB 走恒等快路径，最多8份×64KiB精确字节缓存。非标准广色域若输出通道撞到`<=2`／`>=253`边界，向Rec.709亮度收回5%色度以柔和色域裁切；亮度权重和保持1，alpha和内部像素不变，sRGB／线性sRGB／灰度不走此步。WebP 的 libwebp 直接缩尺后转换是目标帧精度边界；PNG／TIFF 16位抖动与通用 HDR 映射尚未实现。
- 动画 AVIF／HEIC／JXL 只取静图或第一帧；PSD 16／32 位、CMYK 与 RAW 厂商压缩覆盖由对应库能力决定。没有承诺所有相机／所有变体，也未做全格式 fuzz 或全平台矩阵。
- 动态照片探测仅对不超过 256 MiB 的 JPEG／HEIC／MOV／MP4 运行，视频时长读取上限 128 MiB；超过不影响静图原生解码，只是不展示动态事实或时长。`GCamera:MotionPhotoOffset` 兼容解析在 JPEG 前 4 MiB 核对 Google XMP 命名空间与字段，再由文件长度反推偏移并验证 `ftyp`，普通 JPEG 不误判。它不修改像素，也不为了省内存降采样。

## 验证与构建

`src/expanded_format_tests.rs` 与 `testdata/` 覆盖扩展格式的真实探测、目标框解码、非空 RGBA、取消和紧预算，并验证 `rotated.heic` 的容器旋转只应用一次；PSD 另验 3 通道 RLE／未压缩像素精确、跳过128KB元数据及不支持ZIP返回错误；JPEG 2000 验证 JP2 容器与提取的原始 J2K 码流逐像素一致及透明通道。`hdr::tests` 验证白点以下保线性、4.0／2.0／1.0 高光柔和压缩而非直接截白、结果与 heifer SoftShoulder 对照、RGBA alpha 保留、NaN／负值／正无穷与取消；扩展格式测试现场生成 Radiance RGBE 和 RGBA32F OpenEXR 并走探测／预算／显示全链。`color::tests` 与 `raster::tests` 用真实 sRGB／ProPhoto／Gray ICC 验证数值变化、sRGB恒等旁证、alpha保持、广色域边界滚降只收色度且保亮度、PNG cICP优先、JPEG APP2、WebP ICCP、TIFF tag、PSD resource1039、JPEG2000 ICC、BMP／WebP／PSD边界与取消；配置来源及许可见 `testdata/color/README.md`。另含纯 Rust 大 JPEG 路径的 DCT 缩放预览与原生帧解码、65535 尺寸选项、单 strip／逐行 strip TIFF 流式预览、超过 768MiB 的原生细节预算、巨型 TIFF EXIF 跳过与 64 MiB 以下正常 EXIF 测试。动态照片测试覆盖普通 JPEG 负例、MIT 合成 `GCamera:MotionPhotoOffset` 识别与无损提取；真实 Pixel Motion Photo 人工样本在 Release 忽略项中单独执行通过。`export::tests` 新增三格式真实文件头、有限长等比缩放、PNG 透明保留与畸形输入拒绝。核心全量 **62 passed、0 failed、4 ignored**（共66；ignored 为人工大样本／剖析项），另真实 Apple HDR 增益图人工项单独执行通过。核心与应用测试分属不同包，应用当次总数与交付结果看 [开发总进度](../../../开发文档/开发总进度.md)。

本机可复现命令：

```powershell
$env:CARGO_HOME='H:\看图软件\app_gpui\.cargo-home'
$env:RUSTUP_HOME='C:\Users\bewit\.toolchains\rustup'
$env:Path='C:\Users\bewit\.toolchains\cargo\bin;' + $env:Path
cargo fmt --manifest-path crates\still_core\Cargo.toml
cargo clippy --manifest-path crates\still_core\Cargo.toml --release --offline --locked -- -D warnings
cargo test --manifest-path crates\still_core\Cargo.toml --release --offline --locked
cargo build --manifest-path crates\still_core\Cargo.toml --release --offline --locked
```

当前所有权与格式边界见 [STILL 当前架构与边界](../../../开发文档/00-总览/STILL-当前架构与边界.md)。旧内核决议快照与早期格式接入日志已随历史归档清理，当前实现以本 crate 源码、测试和现行架构文档为准。
