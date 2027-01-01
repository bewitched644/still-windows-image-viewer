# 扩展格式回归样本

这些文件只用于 `still_core` 的黑盒探测、真实像素解码、方向、缩放与预算回归。它们不进入发布二进制，也不会在普通看图启动时读取。

| 本地文件 | 用途 | 来源与许可 |
| --- | --- | --- |
| `red.avif` | 800×800 AVIF，验证 AVIS/AVIF 容器、色彩转换与缩放 | Oculante `tests/red-at-12-oclock-with-color-profile-8bpc.avif`，commit `668c83d94230a92b244b56e9d0f8628950350fd2`；Oculante MIT |
| `orange.heic` | 3000×4000 真实 HEIC，验证大图缩放与解码预算 | Oculante `tests/orange.heic`，同上 commit；Oculante MIT |
| `rotated.heic` | 合成 300×200 → 200×300，含容器 `irot`；验证只旋转一次 | LiteView `tests/fixtures/rotated.heic`，commit `b7b3f7ab224e8841d75846924d83f194c661576a`；其 `tests/fixtures/README.md` 声明合成样本为项目原创并采用 MIT |
| `gradient_mesh.jxl` | 2560×2560 JPEG XL，验证容器、浮点帧与透明度转换 | Oculante `tests/gradient_mesh.jxl`，同上 commit；Oculante MIT |
| `sample.psd` | 256×256 8 位 RGB PSD，验证合成像素与 alpha | Oculante `tests/test.psd`，同上 commit；Oculante MIT |
| `shapes_and_text.svg` | 794×1123 含形状、渐变与文本的 SVG | Oculante `tests/shapes_and_text.svg`，同上 commit；Oculante MIT |
| `synthetic.dng` | 384×256 RGGB Bayer 合成 DNG，含灰阶、彩色块与高光 | PicPeak `backend/__tests__/fixtures/raw/synthetic.dng`，commit `98cb2efac137277501a4921d3bc97bc23f729cb0`；其同目录 README 声明为项目原创、MIT、无第三方图像数据 |
| `sample.jp2` | 256×256、8 位、带透明通道的 JPEG 2000 JP2 容器 | Oculante `tests/test.jp2`，commit `668c83d94230a92b244b56e9d0f8628950350fd2`；Oculante MIT |
| `sample.j2k` | 从同一 `jp2c` box 提取的 32,170 字节原始 J2K 码流，用于验证与 JP2 容器逐像素一致 | 由 `sample.jp2` 派生；同一 MIT 来源 |

三份 MIT 许可证全文随样本保存在本目录的 `LICENSE-OCULANTE.txt`、`LICENSE-LITEVIEW.txt`、`LICENSE-PICPEAK.txt`；对应项目原文件也仍保留在 `参考项目/`。

`color/` 另含三份极小真实 ICC 配置：`srgb-rel.icc`（536B）、`prophoto-gamma18-rel.icc`（940B）、`gray-d65-srgb-rel.icc`（328B）。它们取自 `jxl-color 0.7.1` 的 `src/icc/test-profiles/`，上游以 MIT OR Apache-2.0 双许可发布，随附 `LICENSE-MIT` 与 `LICENSE-APACHE`；只用于色彩语义、alpha 与边界回归，不进入普通图片启动数据。
