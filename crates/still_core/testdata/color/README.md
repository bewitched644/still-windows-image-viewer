# 色彩管理回归配置

本目录的极小 ICC profile 取自 `jxl-color 0.7.1` 的 `src/icc/test-profiles/`，
用于 STILL 纯 Rust ICC → sRGB 管线的真实像素回归，不参与应用分发。

- `srgb-rel.icc`：536 B，sRGB 相对色度配置，应近似恒等。
- `prophoto-gamma18-rel.icc`：940 B，ProPhoto gamma 1.8，应产生可测的色域／传递曲线变化。
- `gray-d65-srgb-rel.icc`：328 B，D65 灰度配置，用于验证 GrayAlpha 输入布局。

上游 `jxl-color` 以 MIT OR Apache-2.0 双许可发布；随附其 `LICENSE-MIT` 与
`LICENSE-APACHE`。测试只验证数值行为和 alpha／边界保持，不断言特定显示器的观感。
