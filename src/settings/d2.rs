//! D2 “暮色控制舱” settings surface.
//!
//! The current photograph stays full-bleed behind a dark optical veil. One
//! ink-glass deck holds a slim horizontal category bar, a wide working area,
//! and the apply footer. Each page groups controls into quiet glass cards;
//! planned items stay visibly marked and implemented preferences remain live.

use crate::i18n::{Language, tfmt, tr};
use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, SharedString, Stateful, Window, div, img,
    linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba,
};
use gpui_kit::component::{slider::Slider, switch::Switch};

use super::{AppearanceMode, SettingsSection, trace};
use crate::StillApp;
use crate::controls::{
    Glyph, TITLEBAR_CONTROL_HOVER_FILL, TITLEBAR_CONTROL_IDLE_FILL, titlebar_button,
};
use crate::theme::with_alpha;

mod pages;

const WARM: u32 = crate::theme::WARM_IVORY;
const ACCENT: u32 = crate::theme::COOL_ACCENT;
const ACCENT_DEEP: u32 = crate::theme::COOL_ACCENT_DEEP;
/// 非交互品牌光沿用展陈的近白指示色；控件选中态统一用灰青。
const INDICATOR: u32 = crate::theme::EXHIBITION_INDICATOR;
/// 标题、选中标签与主数值使用的更亮象牙白。
const BRIGHT: u32 = crate::theme::BRIGHT_IVORY;
/// 玻璃卡片上的暖色细描边基色。
const INK_HAIRLINE: u32 = crate::theme::WARM_HAIRLINE;

fn d2_badge(label: &'static str) -> Div {
    div()
        .h(px(22.0))
        .px(px(9.0))
        .rounded_full()
        .border_1()
        .border_color(rgba(with_alpha(ACCENT, 0x3d)))
        .bg(rgba(with_alpha(ACCENT, 0x12)))
        .flex()
        .items_center()
        .gap(px(5.0))
        .text_size(px(11.0))
        .line_height(px(15.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgba(with_alpha(ACCENT, 0xd6)))
        .child(
            div()
                .size(px(4.0))
                .rounded_full()
                .bg(rgba(with_alpha(ACCENT, 0xb8))),
        )
        .child(label)
}

/// 设置内容的最小分组：淡墨玻璃底、柔和描边和一行简洁标题。
/// 每章的卡片共用同一圆角、内边距和标题规格，只在宽度上按内容分配。
fn d2_card(title: &'static str, tag: Option<&'static str>) -> Div {
    d2_card_with_trailing(title, tag.map(|label| d2_badge(label).into_any_element()))
}

fn d2_card_with_action(title: &'static str, action: impl IntoElement) -> Div {
    d2_card_with_trailing(title, Some(action.into_any_element()))
}

fn d2_card_with_trailing(title: &'static str, trailing: Option<AnyElement>) -> Div {
    let mut header = div()
        .w_full()
        .h(px(24.0))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(14.0))
                .line_height(px(20.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba(with_alpha(BRIGHT, 0xf2)))
                .child(title),
        );
    if let Some(trailing) = trailing {
        header = header.child(trailing);
    }
    div()
        .min_w(px(0.0))
        .rounded(px(24.0))
        .border_1()
        .border_color(rgba(with_alpha(INK_HAIRLINE, 0x1f)))
        .bg(linear_gradient(
            150.0,
            linear_color_stop(rgba(0xffffff0f), 0.0),
            linear_color_stop(rgba(0xffffff06), 1.0),
        ))
        .px(px(22.0))
        .pt(px(20.0))
        .pb(px(18.0))
        .flex()
        .flex_col()
        .child(header)
}

fn d2_hairline() -> Div {
    div().w_full().border_t_1().border_color(rgba(0xffffff11))
}

fn d2_planned_row(title: &'static str, subtitle: &'static str, later: &'static str) -> Div {
    div()
        .w_full()
        .h(px(50.0))
        .border_t_1()
        .border_color(rgba(0xffffff11))
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(17.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(with_alpha(WARM, 0xd9)))
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(3.0))
                        .text_size(px(11.0))
                        .line_height(px(14.0))
                        .text_color(rgba(with_alpha(WARM, 0xa6)))
                        .child(subtitle),
                ),
        )
        .child(
            div()
                .text_size(px(11.0))
                .line_height(px(15.0))
                .text_color(rgba(with_alpha(ACCENT, 0xb8)))
                .child(later),
        )
}

fn d2_action_button(id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
    let mut button = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .h(px(34.0))
        .px(px(18.0))
        .rounded(px(12.0))
        .border_1()
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.0))
        .child(label);
    if primary {
        button = button
            .min_w(px(82.0))
            .border_color(rgba(with_alpha(ACCENT, 0xff)))
            .bg(rgb(0x303e43))
            .hover(|style| style.bg(rgba(TITLEBAR_CONTROL_HOVER_FILL)))
            .text_color(rgb(WARM))
            .font_weight(FontWeight::SEMIBOLD);
    } else {
        button = button
            .border_color(rgba(0xffffff38))
            .bg(rgba(TITLEBAR_CONTROL_IDLE_FILL))
            .hover(|style| {
                style
                    .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                    .border_color(rgba(with_alpha(ACCENT, 0xcc)))
            })
            .text_color(rgba(with_alpha(BRIGHT, 0xe6)));
    }
    button
}

fn d2_choice_chip(id: String, label: impl Into<SharedString>, selected: bool) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(SharedString::from(id))
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .h(px(32.0))
        .px(px(13.0))
        .rounded_full()
        .border_1()
        .border_color(rgba(if selected {
            with_alpha(ACCENT, 0xff)
        } else {
            0xffffff2b
        }))
        .bg(rgba(if selected {
            0x303e43ff
        } else {
            TITLEBAR_CONTROL_IDLE_FILL
        }))
        .hover(|style| {
            style
                .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                .border_color(rgba(with_alpha(ACCENT, 0xcc)))
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.0))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(rgba(if selected {
            with_alpha(BRIGHT, 0xff)
        } else {
            with_alpha(WARM, 0xc2)
        }))
        .child(label)
}

/// 界面语言卡：只改草稿，点“应用”后才提交并立即切换整个界面。
fn d2_language_card(app: &StillApp, cx: &mut Context<StillApp>) -> Div {
    let draft_language = app.settings.draft.language;
    let mut chips = div().flex().items_center().gap(px(8.0));
    for language in Language::ALL {
        let chip = d2_choice_chip(
            format!("settings-language-{}", language.key()),
            language.native_name(),
            draft_language == language,
        )
        .aria_label(language.native_name())
        .on_click(cx.listener(move |this, _, _, cx| {
            if this.settings.draft.language != language {
                this.settings.draft.language = language;
                trace(&format!("settings_draft language={}", language.key()));
                cx.notify();
            }
        }));
        chips = chips.child(chip);
    }
    d2_card(tr("界面语言"), None).w_full().child(
        div()
            .mt(px(10.0))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(rgba(with_alpha(WARM, 0x9c)))
                    .child(tr(
                        "选择界面显示语言；点击应用后立即切换，并在下次启动时保持。",
                    )),
            )
            .child(chips),
    )
}

impl StillApp {
    pub(super) fn render_settings_d2(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = window.viewport_size();
        let layout = super::super::layout::soft(
            viewport.width.as_f32() as f64,
            viewport.height.as_f32() as f64,
            window.is_maximized(),
            false,
            1.5,
        );
        let panel = layout.panel;
        let panel_w = panel.width as f32;
        let panel_h = panel.height as f32;
        let draft = &self.settings.draft;
        let photo = self.full_frames[self.index]
            .as_ref()
            .unwrap_or(&self.thumbs[self.index])
            .clone();
        let gain = (draft.wall_brightness / crate::DEFAULT_WALL_BRIGHTNESS).clamp(0.45, 1.5);
        let photo_opacity = if draft.appearance == AppearanceMode::Minimal {
            0.27
        } else {
            (0.33 + (gain - 1.0) * 0.05).clamp(0.29, 0.38)
        };
        // The user's selected photo remains the live backdrop throughout
        // settings. It sits over a static neutral ink-glass material supplied
        // by the final D3D11 pass: no sampled wall palette, no ambient flow.
        let mut surface = div()
            .id("settings-d2-surface")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::close_settings_action))
            .absolute()
            .left(px(panel.left as f32))
            .top(px(panel.top as f32))
            .w(px(panel_w))
            .h(px(panel_h))
            .overflow_hidden()
            .text_color(rgb(WARM))
            .child(
                img(photo)
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover)
                    .opacity(photo_opacity),
            );

        // Drag band and brand header.
        surface = surface.child(
            div()
                .id("settings-d2-drag")
                .absolute()
                .left_0()
                .top_0()
                .w(px(panel_w - 150.0))
                .h(px(72.0))
                .window_control_area(gpui::WindowControlArea::Drag)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(Self::titlebar_mouse_down),
                ),
        );
        surface = surface.child(
            div()
                .absolute()
                .left(px(36.0))
                .top(px(28.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .size(px(26.0))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba((INDICATOR << 8) | 0x70))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .size(px(8.0))
                                .rounded_full()
                                .border_1()
                                .border_color(rgba((INDICATOR << 8) | 0xe6)),
                        ),
                )
                .child(
                    div().flex().flex_col().child(
                        div()
                            .font_family("Noto Serif SC")
                            .text_size(px(14.0))
                            .line_height(px(21.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba(with_alpha(WARM, 0xdf)))
                            .child(tr("静帧  STILL")),
                    ),
                ),
        );
        for (index, (glyph, label)) in [
            (Glyph::Minus, tr("最小化窗口")),
            (
                if window.is_maximized() {
                    Glyph::Restore
                } else {
                    Glyph::Maximize
                },
                tr("最大化或还原窗口"),
            ),
            (Glyph::Close, tr("关闭窗口")),
        ]
        .into_iter()
        .enumerate()
        {
            let mut button = titlebar_button(
                SharedString::from(format!("settings-d2-window-{index}")),
                glyph,
                &self.icons,
                28.0,
                14.0,
            )
            .aria_label(label)
            .absolute()
            .right(px(30.0 + (2 - index) as f32 * 36.0))
            .top(px(22.0));
            button = match index {
                0 => button.on_click(cx.listener(Self::minimize_click)),
                1 => button.on_click(cx.listener(Self::maximize_click)),
                _ => button.on_click(cx.listener(Self::close_window_click)),
            };
            surface = surface.child(button);
        }

        // Compact horizontal categories, a wide content surface, and a fixed
        // apply footer. No sidebar or oversized chapter headline.
        const WORKSPACE_LEFT: f32 = 30.0;
        const WORKSPACE_TOP: f32 = 94.0;
        const WORKSPACE_BOTTOM: f32 = 26.0;
        const TAB_HEIGHT: f32 = 66.0;
        const FOOTER_HEIGHT: f32 = 68.0;
        let workspace_w = panel_w - WORKSPACE_LEFT * 2.0;
        let workspace_h = (panel_h - WORKSPACE_TOP - WORKSPACE_BOTTOM).max(320.0);
        let main_w = workspace_w;
        let content_h = (workspace_h - TAB_HEIGHT - FOOTER_HEIGHT).max(1.0);
        let chapters = self.render_d2_chapters(cx);
        let pages = self.render_d2_pages(main_w, content_h, cx);
        let reset = div()
            .id("settings-d2-reset")
            .role(gpui::Role::Button)
            .aria_label(tr("恢复默认"))
            .px(px(10.0))
            .py(px(8.0))
            .text_size(px(12.5))
            .text_color(rgba(with_alpha(WARM, 0xb8)))
            .hover(|style| style.text_color(rgba(with_alpha(WARM, 0xc0))))
            .cursor_pointer()
            .child(tr("恢复默认"))
            .on_click(cx.listener(Self::reset_settings_click));
        let cancel = d2_action_button("settings-d2-cancel", tr("取消"), false)
            .on_click(cx.listener(Self::close_settings_click));
        let apply = d2_action_button("settings-d2-apply", tr("应用"), true)
            .on_click(cx.listener(Self::apply_settings_click));
        let actions = div()
            .id("settings-d2-actions")
            .absolute()
            .right(px(24.0))
            .bottom(px(17.0))
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(reset)
            .child(cancel)
            .child(apply);
        let footer_line = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(FOOTER_HEIGHT - 1.0))
            .h(px(1.0))
            .bg(rgba(with_alpha(WARM, 0x1f)));
        let main_area = div()
            .relative()
            .w(px(main_w))
            .h(px((workspace_h - TAB_HEIGHT).max(1.0)))
            .flex_shrink_0()
            .child(pages)
            .child(footer_line)
            .child(actions);
        let workspace = div()
            .id("settings-d2-deck")
            .absolute()
            .left(px(WORKSPACE_LEFT))
            .top(px(WORKSPACE_TOP))
            .w(px(workspace_w))
            .h(px(workspace_h))
            .rounded(px(32.0))
            .overflow_hidden()
            .border_1()
            .border_color(rgba(with_alpha(INK_HAIRLINE, 0x38)))
            .bg(linear_gradient(
                135.0,
                linear_color_stop(rgba(0x252c30ea), 0.0),
                linear_color_stop(rgba(0x161b1fda), 1.0),
            ))
            .flex()
            .flex_col()
            .child(chapters)
            .child(main_area);
        surface.child(workspace).into_any_element()
    }

    fn render_d2_chapters(&self, cx: &mut Context<Self>) -> AnyElement {
        let dirty = self.settings.dirty();
        let mut tabs = div()
            .w_full()
            .h(px(66.0))
            .flex_shrink_0()
            .px(px(28.0))
            .border_b_1()
            .border_color(rgba(with_alpha(WARM, 0x1c)))
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(
                div()
                    .mr(px(14.0))
                    .font_family("Noto Serif SC")
                    .text_size(px(24.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(with_alpha(WARM, 0xf2)))
                    .child(tr("设置")),
            );
        for (section, _number, label) in SettingsSection::ALL {
            let selected = self.settings.section == section;
            let label = tr(label);
            tabs = tabs.child(
                div()
                    .id(SharedString::from(format!(
                        "settings-d2-nav-{}",
                        section.key()
                    )))
                    .role(gpui::Role::Button)
                    .aria_label(tfmt("设置章节：{label}", &[("label", &label)]))
                    .h(px(36.0))
                    .px(px(14.0))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(if selected {
                        with_alpha(ACCENT, 0x70)
                    } else {
                        0xffffff00
                    }))
                    .bg(rgba(if selected { 0x303e43ff } else { 0x00000000 }))
                    .hover(|style| style.bg(rgba(0x17323c9c)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(13.0))
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(rgba(if selected {
                        with_alpha(BRIGHT, 0xff)
                    } else {
                        with_alpha(WARM, 0xa8)
                    }))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.settings.section != section {
                            this.settings.section = section;
                            trace(&format!("settings_section={}", section.key()));
                            cx.notify();
                        }
                    })),
            );
        }
        tabs.child(
            div()
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(div().size(px(6.0)).rounded_full().bg(rgb(if dirty {
                    ACCENT
                } else {
                    0x6f9ba6
                })))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(rgba(with_alpha(WARM, 0xa8)))
                        .child(if dirty {
                            tr("有更改")
                        } else {
                            tr("已应用")
                        }),
                ),
        )
        .into_any_element()
    }
}

impl StillApp {
    fn render_d2_pages(&self, width: f32, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let page = match self.settings.section {
            SettingsSection::Appearance => self.d2_appearance_page(width, cx),
            SettingsSection::View => d2_view_page(self, width, cx),
            SettingsSection::Ai => d2_ai_page(width),
            SettingsSection::Tray => pages::d2_tray_page(self, width, cx),
            SettingsSection::System => d2_system_page(self, width, cx),
            SettingsSection::Output => pages::d2_output_page(self, width, cx),
            SettingsSection::About => pages::d2_about_page(width),
        };
        div()
            .w(px(width))
            .h(px(height))
            .flex_shrink_0()
            .relative()
            .child(page)
            .into_any_element()
    }

    fn d2_appearance_page(&self, _width: f32, cx: &mut Context<Self>) -> AnyElement {
        let draft = &self.settings.draft;
        let selected_exhibition = draft.appearance == AppearanceMode::Exhibition;
        let selected_minimal = !selected_exhibition;
        let exhibition = d2_mode_button(
            "settings-d2-mode-exhibition",
            tr("展陈模式"),
            tr("图片 · 展签 · 留白"),
            if selected_exhibition {
                tr("当前")
            } else {
                ""
            },
            selected_exhibition,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if this.settings.draft.appearance != AppearanceMode::Exhibition {
                this.settings.draft.appearance = AppearanceMode::Exhibition;
                trace("settings_draft appearance=exhibition");
                cx.notify();
            }
        }));
        let minimal = d2_mode_button(
            "settings-d2-mode-minimal",
            tr("极简模式"),
            tr("透明图片与同宽信息栏"),
            if selected_minimal { tr("当前") } else { "" },
            selected_minimal,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if this.settings.draft.appearance != AppearanceMode::Minimal {
                this.settings.draft.appearance = AppearanceMode::Minimal;
                trace("settings_draft appearance=minimal");
                cx.notify();
            }
        }));
        let modes = d2_card(tr("观看模式"), None)
            .flex_1()
            .h(px(300.0))
            .child(div().mt(px(16.0)).w_full().child(exhibition))
            .child(div().w_full().child(minimal))
            .child(
                div()
                    .mt(px(4.0))
                    .text_size(px(11.5))
                    .line_height(px(18.0))
                    .text_color(rgba(with_alpha(WARM, 0x88)))
                    .child(tr("切换只改变呈现，不改动原图。")),
            );

        // The two appearances own different settings. Exhibition controls the
        // gallery wall, labels and histogram; minimal controls its floating
        // disclosure toolbar and same-width acrylic rail.
        if draft.appearance == AppearanceMode::Minimal {
            return d2_minimal_appearance_page(self, modes, cx);
        }

        let dynamic = Switch::new("settings-dynamic-color")
            .checked(draft.dynamic_color)
            .color(rgb(ACCENT_DEEP))
            .accessibility_label(tr("跟随图片动态取色"))
            .on_change(cx.listener(|this, checked: &bool, _window, cx| {
                this.settings.draft.dynamic_color = *checked;
                trace(&format!("settings_draft dynamic_color={checked}"));
                cx.notify();
            }));
        let flow = Switch::new("settings-ambient-flow")
            .checked(draft.ambient_flow)
            .color(rgb(ACCENT_DEEP))
            .accessibility_label(tr("背景颜色自动流转"))
            .on_change(cx.listener(|this, checked: &bool, _window, cx| {
                this.settings.draft.ambient_flow = *checked;
                this.ensure_ambient_ticker(cx);
                trace(&format!("settings_draft ambient_flow={checked}"));
                cx.notify();
            }));
        let dynamic_row = d2_switch_row(
            tr("跟随图片动态取色"),
            tr("提取当前图片的真实代表色"),
            dynamic.into_any_element(),
            true,
        );
        let flow_row = d2_switch_row(
            tr("背景颜色自动流转"),
            tr("缓慢过渡，不抢主体"),
            flow.into_any_element(),
            true,
        );
        let percent = format!("{:.0}", draft.wall_brightness * 100.0);
        let brightness = Slider::new(&self.settings.brightness_slider)
            .accessibility_label(tr("墙面明度"))
            .bg(rgb(ACCENT_DEEP))
            .text_color(rgb(ACCENT_DEEP));
        let ambient = d2_card(tr("环境光"), None)
            .flex_1()
            .h(px(300.0))
            .child(
                div()
                    .mt(px(16.0))
                    .w_full()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(
                        div()
                            .pb(px(5.0))
                            .text_size(px(12.5))
                            .line_height(px(18.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba(with_alpha(WARM, 0xc7)))
                            .child(tr("墙面明度")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .child(
                                div()
                                    .font_family("Bahnschrift")
                                    .text_size(px(32.0))
                                    .line_height(px(32.0))
                                    .font_weight(FontWeight::LIGHT)
                                    .text_color(rgb(BRIGHT))
                                    .child(percent),
                            )
                            .child(
                                div()
                                    .pb(px(2.0))
                                    .pl(px(3.0))
                                    .text_size(px(12.5))
                                    .text_color(rgba(with_alpha(WARM, 0xb8)))
                                    .child("%"),
                            ),
                    ),
            )
            .child(div().mt(px(12.0)).w_full().child(brightness))
            .child(
                div()
                    .mt(px(14.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(dynamic_row)
                    .child(flow_row),
            );

        let info = Switch::new("settings-show-image-info")
            .checked(draft.show_image_info)
            .color(rgb(ACCENT_DEEP))
            .accessibility_label(tr("显示图片信息"))
            .on_change(cx.listener(|this, checked: &bool, _window, cx| {
                this.settings.draft.show_image_info = *checked;
                trace(&format!("settings_draft show_image_info={checked}"));
                cx.notify();
            }));
        let histogram = Switch::new("settings-show-histogram")
            .checked(draft.show_histogram)
            .color(rgb(ACCENT_DEEP))
            .accessibility_label(tr("显示色彩直方图"))
            .on_change(cx.listener(|this, checked: &bool, _window, cx| {
                this.settings.draft.show_histogram = *checked;
                trace(&format!("settings_draft show_histogram={checked}"));
                cx.notify();
            }));
        let details = d2_card(tr("展签与细节"), None)
            .flex_1()
            .h(px(300.0))
            .child(
                div()
                    .mt(px(16.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(d2_switch_row(
                        tr("显示图片信息"),
                        tr("在右侧保留玻璃展签"),
                        info.into_any_element(),
                        false,
                    ))
                    .child(d2_switch_row(
                        tr("显示色彩直方图"),
                        tr("显示真实的 RGB 分布"),
                        histogram.into_any_element(),
                        true,
                    )),
            )
            .child(d2_plain_setting_row(
                tr("展签留白"),
                tr("宽松"),
                tr("后续接入"),
            ))
            .child(d2_plain_setting_row(
                tr("颗粒与暗角"),
                tr("保留轻颗粒"),
                tr("后续接入"),
            ));

        div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .px(px(26.0))
            .pt(px(24.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(16.0))
                    .child(modes)
                    .child(ambient)
                    .child(details),
            )
            .child(
                div()
                    .mt(px(16.0))
                    .w_full()
                    .child(d2_language_card(self, cx)),
            )
            .into_any_element()
    }
}

fn d2_minimal_appearance_page(
    app: &StillApp,
    modes: Div,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    let draft = &app.settings.draft;
    let auto_hide = draft.minimal_auto_hide_top;
    let auto_hide_switch = Switch::new("settings-minimal-auto-hide-top")
        .checked(auto_hide)
        .color(rgb(ACCENT_DEEP))
        .accessibility_label(tr("极简模式自动隐藏上方控件"))
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.settings.draft.minimal_auto_hide_top = *checked;
            trace(&format!("settings_draft minimal_auto_hide_top={checked}"));
            cx.notify();
        }));

    let mut delays = div().mt(px(12.0)).flex().items_center().gap(px(7.0));
    for seconds in [1u32, 2, 3, 5] {
        let chip = d2_choice_chip(
            format!("settings-minimal-top-delay-{seconds}"),
            tfmt("{seconds} 秒", &[("seconds", &seconds)]),
            draft.minimal_top_hide_delay_secs == seconds,
        );
        let chip = if auto_hide {
            chip.on_click(cx.listener(move |this, _, _, cx| {
                this.settings.draft.minimal_top_hide_delay_secs = seconds;
                trace(&format!("settings_draft minimal_top_hide_delay={seconds}"));
                cx.notify();
            }))
        } else {
            chip.opacity(0.38)
        };
        delays = delays.child(chip);
    }

    let top_card = d2_card(tr("上方控件"), None)
        .flex_1()
        .h(px(300.0))
        .child(div().mt(px(12.0)).w_full().child(d2_switch_row(
            tr("自动隐藏上方控件"),
            tr("闲置后收起顶部按钮、模式切换与拖动区域"),
            auto_hide_switch.into_any_element(),
            false,
        )))
        .child(
            div()
                .mt(px(14.0))
                .text_size(px(12.5))
                .line_height(px(18.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if auto_hide {
                    rgba(with_alpha(WARM, 0xc7))
                } else {
                    rgba(with_alpha(WARM, 0x80))
                })
                .child(tr("停留时长")),
        )
        .child(delays)
        .child(
            div()
                .mt(px(14.0))
                .text_size(px(11.5))
                .line_height(px(18.0))
                .text_color(rgba(with_alpha(WARM, 0x88)))
                .child(if auto_hide {
                    tr("鼠标移到照片上方时立即显示。")
                } else {
                    tr("上方控件将始终显示。")
                }),
        );

    let dynamic = Switch::new("settings-dynamic-color")
        .checked(draft.dynamic_color)
        .color(rgb(ACCENT_DEEP))
        .accessibility_label(tr("极简底栏跟随图片取色"))
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.settings.draft.dynamic_color = *checked;
            trace(&format!("settings_draft dynamic_color={checked}"));
            cx.notify();
        }));
    let percent = format!("{:.0}", draft.wall_brightness * 100.0);
    let brightness = Slider::new(&app.settings.brightness_slider)
        .accessibility_label(tr("极简底栏明度"))
        .bg(rgb(ACCENT_DEEP))
        .text_color(rgb(ACCENT_DEEP));
    let rail = d2_card(tr("底栏与取色"), None)
        .flex_1()
        .h(px(300.0))
        .child(
            div()
                .mt(px(18.0))
                .w_full()
                .flex()
                .items_end()
                .justify_between()
                .child(
                    div()
                        .pb(px(4.0))
                        .text_size(px(12.5))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(with_alpha(WARM, 0xc7)))
                        .child(tr("底栏明度")),
                )
                .child(
                    div()
                        .flex()
                        .items_end()
                        .child(
                            div()
                                .font_family("Bahnschrift")
                                .text_size(px(32.0))
                                .line_height(px(32.0))
                                .font_weight(FontWeight::LIGHT)
                                .text_color(rgb(BRIGHT))
                                .child(percent),
                        )
                        .child(
                            div()
                                .pb(px(2.0))
                                .pl(px(3.0))
                                .text_size(px(12.5))
                                .text_color(rgba(with_alpha(WARM, 0xb8)))
                                .child("%"),
                        ),
                ),
        )
        .child(div().mt(px(12.0)).w_full().child(brightness))
        .child(div().mt(px(16.0)).w_full().child(d2_switch_row(
            tr("底栏跟随图片取色"),
            tr("使用当前图片的真实代表色"),
            dynamic.into_any_element(),
            true,
        )));

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .px(px(26.0))
        .pt(px(24.0))
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(16.0))
                .child(modes)
                .child(top_card)
                .child(rail),
        )
        .child(div().mt(px(16.0)).w_full().child(d2_language_card(app, cx)))
        .into_any_element()
}

fn d2_mode_button(
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    right: &'static str,
    selected: bool,
) -> Stateful<Div> {
    let ring = div()
        .size(px(16.0))
        .rounded_full()
        .border_1()
        .border_color(rgba(if selected {
            with_alpha(ACCENT, 0xed)
        } else {
            with_alpha(WARM, 0x70)
        }));
    let ring = if selected {
        ring.flex()
            .items_center()
            .justify_center()
            .child(div().size(px(6.0)).rounded_full().bg(rgb(ACCENT)))
    } else {
        ring
    };
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(title)
        .w_full()
        .h(px(56.0))
        .mb(px(8.0))
        .px(px(14.0))
        .rounded(px(16.0))
        .border_1()
        .border_color(rgba(if selected {
            with_alpha(ACCENT, 0x73)
        } else {
            with_alpha(INK_HAIRLINE, 0x24)
        }))
        .bg(rgba(if selected {
            0x2d444de8
        } else {
            TITLEBAR_CONTROL_IDLE_FILL
        }))
        .hover(|style| {
            style
                .bg(rgba(0x38545e80))
                .border_color(rgba(with_alpha(ACCENT, 0xcc)))
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(ring)
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(rgba(if selected {
                            with_alpha(BRIGHT, 0xff)
                        } else {
                            with_alpha(BRIGHT, 0xd9)
                        }))
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(2.0))
                        .text_size(px(11.5))
                        .line_height(px(15.0))
                        .text_color(rgba(with_alpha(WARM, 0x9c)))
                        .child(subtitle),
                ),
        )
        .when(!right.is_empty(), |card| {
            card.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(15.0))
                    .text_color(rgba(if selected {
                        with_alpha(ACCENT, 0xd9)
                    } else {
                        with_alpha(WARM, 0xa8)
                    }))
                    .child(right),
            )
        })
}

fn d2_switch_row(
    title: &'static str,
    subtitle: &'static str,
    trailing: AnyElement,
    divider: bool,
) -> Div {
    let row = div()
        .w_full()
        .h(px(52.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(with_alpha(WARM, 0xed)))
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(2.0))
                        .text_size(px(11.5))
                        .line_height(px(15.0))
                        .text_color(rgba(with_alpha(WARM, 0x9e)))
                        .child(subtitle),
                ),
        )
        .child(trailing);
    if divider {
        row.border_t_1().border_color(rgba(0xffffff11))
    } else {
        row
    }
}

fn d2_plain_setting_row(title: &'static str, value: &'static str, note: &'static str) -> Div {
    d2_hairline()
        .h(px(43.0))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(12.5))
                .line_height(px(18.0))
                .text_color(rgba(with_alpha(WARM, 0xc7)))
                .child(title),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(rgba(with_alpha(WARM, 0xc2)))
                        .child(value),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgba(with_alpha(ACCENT, 0xb8)))
                        .child(note),
                ),
        )
}

fn d2_value_row(
    title: &'static str,
    value: impl Into<SharedString>,
    note: impl Into<SharedString>,
) -> Div {
    d2_hairline()
        .h(px(40.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(12.5))
                .line_height(px(18.0))
                .text_color(rgba(with_alpha(WARM, 0xad)))
                .child(title),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .line_height(px(18.0))
                        .text_color(rgba(with_alpha(WARM, 0xeb)))
                        .child(value.into()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgba(with_alpha(ACCENT, 0xb8)))
                        .child(note.into()),
                ),
        )
}

fn d2_keycap(label: &'static str) -> Div {
    div()
        .h(px(26.0))
        .px(px(9.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(rgba(with_alpha(INK_HAIRLINE, 0x30)))
        .bg(rgba(0x0d14185c))
        .flex()
        .items_center()
        .text_size(px(11.5))
        .line_height(px(15.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgba(with_alpha(WARM, 0xd4)))
        .child(label)
}

fn d2_shortcut_row(label: &'static str, hint: &'static str, key: &'static str) -> Div {
    d2_hairline()
        .h(px(47.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(12.5))
                .line_height(px(18.0))
                .text_color(rgba(with_alpha(WARM, 0xd4)))
                .child(label),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgba(with_alpha(ACCENT, 0xb3)))
                        .child(hint),
                )
                .child(d2_keycap(key)),
        )
}

fn d2_view_page(app: &StillApp, _width: f32, cx: &mut Context<StillApp>) -> AnyElement {
    let favorites_only = app.settings.draft.favorites_only;
    let interval = app.settings.draft.slideshow_interval_secs;
    let slideshow_loop = app.settings.draft.slideshow_loop;

    let all = d2_mode_button(
        "settings-d2-favorites-all",
        tr("全部照片"),
        tr("当前列表正常切换"),
        "",
        !favorites_only,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.settings.draft.favorites_only = false;
        trace("settings_draft favorites_only=false");
        cx.notify();
    }));
    let only = d2_mode_button(
        "settings-d2-favorites-only",
        tr("只看收藏"),
        tr("仅显示与切换收藏"),
        "",
        favorites_only,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.settings.draft.favorites_only = true;
        trace("settings_draft favorites_only=true");
        cx.notify();
    }));
    let mut favorites_card = d2_card(tr("收藏与筛选"), None)
        .flex_1()
        .h(px(408.0))
        .child(
            div()
                .mt(px(14.0))
                .w_full()
                .flex()
                .gap(px(8.0))
                .child(div().flex_1().child(all))
                .child(div().flex_1().child(only)),
        )
        .child(
            div()
                .mt(px(2.0))
                .text_size(px(11.5))
                .line_height(px(17.0))
                .text_color(rgba(with_alpha(ACCENT, 0xd0)))
                .child(tfmt(
                    "{} 个可用 · {} 个失效 · 按 F 收藏",
                    &[
                        ("", &(app.favorites_store.available_count())),
                        ("", &(app.favorites_store.missing_count())),
                    ],
                )),
        );
    if app.favorites_store.entries().is_empty() {
        favorites_card = favorites_card.child(
            div()
                .mt(px(10.0))
                .text_size(px(11.5))
                .line_height(px(18.0))
                .text_color(rgba(with_alpha(WARM, 0x88)))
                .child(tr("还没有收藏 · 返回照片后按 F 或点击心形添加。")),
        );
    } else {
        for (index, path) in app.favorites_store.entries().iter().take(5).enumerate() {
            let exists = path.is_file();
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let parent = path
                .parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default();
            let owned = path.clone();
            let row = div()
                .id(SharedString::from(format!("favorite-entry-{index}")))
                .w_full()
                .h(px(41.0))
                .border_t_1()
                .border_color(rgba(0xffffff11))
                .flex()
                .items_center()
                .gap(px(9.0))
                .px(px(6.0))
                .rounded(px(8.0))
                .when(exists, |row| {
                    row.cursor_pointer()
                        .hover(|style| style.bg(rgba(TITLEBAR_CONTROL_HOVER_FILL)))
                })
                .child(div().size(px(6.0)).rounded_full().bg(rgb(if exists {
                    ACCENT
                } else {
                    0x8a7770
                })))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(if exists {
                                    with_alpha(WARM, 0xe0)
                                } else {
                                    with_alpha(WARM, 0x88)
                                }))
                                .child(name),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.0))
                                .line_height(px(14.0))
                                .text_color(rgba(if exists {
                                    with_alpha(WARM, 0x88)
                                } else {
                                    0xd99282c0
                                }))
                                .child(if exists {
                                    parent
                                } else {
                                    tfmt("已失效 · {parent}", &[("parent", &parent)])
                                }),
                        ),
                );
            favorites_card = favorites_card.child(if exists {
                row.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_saved_path_from_settings(owned.clone(), true, window, cx);
                }))
            } else {
                row
            });
        }
        if app.favorites_store.entries().len() > 5 {
            favorites_card = favorites_card.child(
                div()
                    .pt(px(7.0))
                    .text_size(px(11.0))
                    .line_height(px(15.0))
                    .text_color(rgba(with_alpha(ACCENT, 0xa8)))
                    .child(tfmt(
                        "另有 {} 个收藏",
                        &[("", &(app.favorites_store.entries().len() - 5))],
                    )),
            );
        }
    }

    let mut interval_row = div().flex().items_center().gap(px(8.0));
    for seconds in crate::slideshow::INTERVALS {
        interval_row = interval_row.child(
            d2_choice_chip(
                format!("slideshow-interval-{seconds}"),
                tfmt("{seconds} 秒", &[("seconds", &seconds)]),
                interval == seconds,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings.draft.slideshow_interval_secs = seconds;
                trace(&format!("settings_draft slideshow_interval={seconds}"));
                cx.notify();
            })),
        );
    }
    let once = d2_mode_button(
        "slideshow-mode-once",
        tr("单次播放"),
        tr("到最后一张停止前进"),
        if slideshow_loop { "" } else { tr("当前") },
        !slideshow_loop,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.settings.draft.slideshow_loop = false;
        trace("settings_draft slideshow_loop=false");
        cx.notify();
    }));
    let looping = d2_mode_button(
        "slideshow-mode-loop",
        tr("循环播放"),
        tr("到最后一张后回到第一张"),
        if slideshow_loop { tr("当前") } else { "" },
        slideshow_loop,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.settings.draft.slideshow_loop = true;
        trace("settings_draft slideshow_loop=true");
        cx.notify();
    }));
    let slideshow_card = d2_card(tr("幻灯片播放"), None)
        .flex_1()
        .h(px(408.0))
        .child(
            div()
                .mt(px(18.0))
                .text_size(px(12.5))
                .line_height(px(18.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(with_alpha(WARM, 0xc7)))
                .child(tr("每张停留")),
        )
        .child(div().mt(px(10.0)).child(interval_row))
        .child(
            div()
                .mt(px(18.0))
                .text_size(px(12.5))
                .line_height(px(18.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(with_alpha(WARM, 0xc7)))
                .child(tr("播放方式")),
        )
        .child(div().mt(px(10.0)).child(once).child(looping))
        .child(
            div()
                .mt_auto()
                .w_full()
                .border_t_1()
                .border_color(rgba(0xffffff11))
                .pt(px(13.0))
                .text_size(px(11.5))
                .line_height(px(17.0))
                .text_color(rgba(with_alpha(WARM, 0x88)))
                .child(tr("F5 开始 · Esc 或双击退出")),
        );

    let orientation = app.view_orientation.summary();
    let shortcuts_card = d2_card(tr("实际像素与方向"), None)
        .flex_1()
        .h(px(408.0))
        .child(
            div()
                .mt(px(16.0))
                .w_full()
                .h(px(32.0))
                .px(px(11.0))
                .rounded(px(11.0))
                .border_1()
                .border_color(rgba(with_alpha(ACCENT, 0x33)))
                .bg(rgba(with_alpha(ACCENT, 0x10)))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(div().size(px(5.0)).rounded_full().bg(rgb(ACCENT)))
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgba(with_alpha(ACCENT, 0xd9)))
                        .child(tfmt(
                            "当前照片方向：{orientation}",
                            &[("orientation", &orientation)],
                        )),
                ),
        )
        .child(
            div()
                .mt(px(12.0))
                .w_full()
                .flex()
                .flex_col()
                .child(d2_shortcut_row(tr("实际大小 100%"), tr("物理像素"), "1"))
                .child(d2_shortcut_row(tr("顺时针旋转"), "90°", "R"))
                .child(d2_shortcut_row(
                    tr("水平 / 垂直翻转"),
                    tr("仅查看"),
                    "X / Y",
                ))
                .child(d2_shortcut_row(
                    tr("只看收藏 / 收藏"),
                    tr("可切换"),
                    "Ctrl+F / F",
                )),
        )
        .child(
            div()
                .mt_auto()
                .pt(px(12.0))
                .text_size(px(11.5))
                .line_height(px(17.0))
                .text_color(rgba(with_alpha(WARM, 0x88)))
                .child(tr("旋转与翻转仅影响本次查看，不改写原图。")),
        );

    div()
        .w_full()
        .h_full()
        .flex()
        .items_start()
        .gap(px(16.0))
        .px(px(26.0))
        .pt(px(24.0))
        .child(favorites_card)
        .child(slideshow_card)
        .child(shortcuts_card)
        .into_any_element()
}

fn d2_ai_page(_width: f32) -> AnyElement {
    let intro = d2_card(tr("AI 旁白"), Some(tr("规划 S6")))
        .flex_1()
        .h(px(336.0))
        .child(
            div()
                .mt(px(20.0))
                .font_family("Noto Serif SC")
                .text_size(px(25.0))
                .line_height(px(38.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(with_alpha(BRIGHT, 0xe6)))
                .child(tr("只在被邀请时，"))
                .child(tr("描述这张照片。")),
        )
        .child(
            div()
                .mt(px(12.0))
                .text_size(px(12.0))
                .line_height(px(21.0))
                .text_color(rgba(with_alpha(WARM, 0xa3)))
                .child(tr("本地模型与旁白尚未接入。"))
                .child(tr("当前不调用网络，也不会上传图片或生成文字。")),
        )
        .child(
            div()
                .mt_auto()
                .w_full()
                .rounded(px(16.0))
                .border_1()
                .border_color(rgba(with_alpha(ACCENT, 0x2e)))
                .bg(rgba(with_alpha(ACCENT, 0x0d)))
                .px(px(14.0))
                .py(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .size(px(5.0))
                                .rounded_full()
                                .bg(rgba(with_alpha(ACCENT, 0xb8))),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(17.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(with_alpha(ACCENT, 0xd9)))
                                .child(tr("当前关闭 · 未接入模型")),
                        ),
                )
                .child(
                    div()
                        .mt(px(6.0))
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgba(with_alpha(WARM, 0xa3)))
                        .child(tr("默认离线 · 可关闭 · 原图不出本机")),
                ),
        );

    let style_chip = |label: &'static str, selected: bool| {
        div()
            .h(px(33.0))
            .px(px(12.0))
            .rounded(px(11.0))
            .border_1()
            .border_color(rgba(if selected {
                with_alpha(ACCENT, 0x73)
            } else {
                with_alpha(INK_HAIRLINE, 0x24)
            }))
            .bg(rgba(if selected {
                0x2d444de8
            } else {
                TITLEBAR_CONTROL_IDLE_FILL
            }))
            .flex()
            .items_center()
            .text_size(px(11.5))
            .line_height(px(16.0))
            .font_weight(if selected {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .text_color(rgba(if selected {
                with_alpha(ACCENT, 0xe0)
            } else {
                with_alpha(WARM, 0xa6)
            }))
            .child(label)
    };
    let style = d2_card(tr("旁白文风"), Some(tr("规划 S6")))
        .flex_1()
        .h(px(336.0))
        .child(
            div()
                .mt(px(18.0))
                .flex()
                .gap(px(6.0))
                .child(style_chip(tr("静观"), true))
                .child(style_chip(tr("冷幽默"), false))
                .child(style_chip(tr("黑色幽默"), false)),
        )
        .child(
            div()
                .mt(px(10.0))
                .text_size(px(11.5))
                .line_height(px(17.0))
                .text_color(rgba(with_alpha(WARM, 0x88)))
                .child(tr("模型与版式约束确定后开放选择。")),
        )
        .child(
            div()
                .mt(px(18.0))
                .w_full()
                .flex()
                .flex_col()
                .child(d2_planned_row(
                    tr("把描述放在照片之外"),
                    tr("不覆盖主体，不替画面抢注意力"),
                    tr("原则"),
                ))
                .child(d2_planned_row(
                    tr("同一张图换一句不重看"),
                    tr("按图片缓存必要特征与旁白"),
                    "S6",
                )),
        )
        .child(
            div()
                .mt_auto()
                .font_family("Noto Serif SC")
                .text_size(px(15.0))
                .line_height(px(24.0))
                .text_color(rgba(with_alpha(WARM, 0xa6)))
                .child(div().child(tr("安静的文字像展签，")))
                .child(div().child(tr("只在目光离开照片时被读到。"))),
        );

    let mini_card = |title: &'static str, copy: &'static str, selected: bool| {
        div()
            .flex_1()
            .min_w_0()
            .h(px(68.0))
            .px(px(12.0))
            .pt(px(10.0))
            .rounded(px(14.0))
            .border_1()
            .border_color(rgba(if selected {
                with_alpha(ACCENT, 0x4d)
            } else {
                with_alpha(INK_HAIRLINE, 0x1f)
            }))
            .bg(rgba(if selected {
                with_alpha(ACCENT, 0x12)
            } else {
                0xffffff08
            }))
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(17.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(if selected {
                        with_alpha(BRIGHT, 0xd4)
                    } else {
                        with_alpha(WARM, 0xb8)
                    }))
                    .child(title),
            )
            .child(
                div()
                    .mt(px(4.0))
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(rgba(if selected {
                        with_alpha(WARM, 0xa6)
                    } else {
                        with_alpha(WARM, 0x8c)
                    }))
                    .child(copy),
            )
    };
    let generation = d2_card(tr("生成方式与隐私"), Some(tr("规划 S6")))
        .flex_1()
        .h(px(336.0))
        .child(
            div()
                .mt(px(16.0))
                .w_full()
                .flex()
                .gap(px(8.0))
                .child(mini_card(
                    tr("本地小模型"),
                    tr("免费、离线 · 首次按需下载"),
                    true,
                ))
                .child(mini_card(
                    tr("云端 API"),
                    tr("自备 Key · 由用户主动开启"),
                    false,
                )),
        )
        .child(
            div()
                .mt_auto()
                .pb(px(4.0))
                .flex()
                .flex_col()
                .gap(px(7.0))
                .child(d2_policy_row(tr("联网调用"), tr("默认关闭")))
                .child(d2_policy_row(tr("上传原图"), tr("不会发生")))
                .child(d2_policy_row(tr("位置与相机信息"), tr("发送前移除")))
                .child(d2_policy_row(tr("云端密钥"), tr("只存本机"))),
        );

    div()
        .w_full()
        .h_full()
        .flex()
        .items_start()
        .gap(px(16.0))
        .px(px(26.0))
        .pt(px(24.0))
        .child(intro)
        .child(style)
        .child(generation)
        .into_any_element()
}

fn d2_policy_row(label: &'static str, value: &'static str) -> Div {
    div()
        .w_full()
        .h(px(20.0))
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(11.5))
        .line_height(px(16.0))
        .text_color(rgba(with_alpha(WARM, 0xa3)))
        .child(label)
        .child(
            div()
                .text_color(rgba(with_alpha(ACCENT, 0xc7)))
                .font_weight(FontWeight::MEDIUM)
                .child(value),
        )
}

fn d2_system_page(app: &StillApp, _width: f32, cx: &mut Context<StillApp>) -> AnyElement {
    let association = crate::file_association::current_status();
    let all_default = association.all_default();
    let ready = association.ready();
    let status_line = if all_default {
        tfmt(
            "{}/{} 种图片 · {}",
            &[
                ("", &(association.default_count)),
                ("", &(association.total)),
                (
                    "",
                    &(if app.association_guard_enabled {
                        tr("防篡改守护中")
                    } else {
                        tr("防篡改已暂停")
                    }),
                ),
            ],
        )
    } else if ready {
        tfmt(
            "已注册候选 · 当前默认 {}/{} 种",
            &[
                ("", &(association.default_count)),
                ("", &(association.total)),
            ],
        )
    } else if association.registered {
        tr("程序路径已变化，需要刷新").to_owned()
    } else {
        tr("尚未登记为 Windows 看图候选").to_owned()
    };
    let detail = app.association_feedback.clone().unwrap_or_else(|| {
        tr("自动登记图片格式并接管每用户打开方式；受系统保护的格式也可直接打开。").to_owned()
    });
    let button_label = if all_default {
        tr("重新登记关联")
    } else {
        tr("设为默认看图")
    };
    let tint = if ready { ACCENT } else { 0xb9a99b };
    let default_card = div()
        .w_full()
        .flex_shrink_0()
        .rounded(px(24.0))
        .border_1()
        .border_color(rgba(if all_default {
            with_alpha(ACCENT, 0x4d)
        } else {
            with_alpha(INK_HAIRLINE, 0x1f)
        }))
        .bg(linear_gradient(
            150.0,
            linear_color_stop(rgba(0xffffff0f), 0.0),
            linear_color_stop(rgba(0xffffff06), 1.0),
        ))
        .px(px(24.0))
        .py(px(18.0))
        .flex()
        .items_center()
        .gap(px(16.0))
        .child(
            div()
                .flex_shrink_0()
                .size(px(36.0))
                .rounded_full()
                .border_1()
                .border_color(rgba(if ready {
                    with_alpha(ACCENT, 0x38)
                } else {
                    with_alpha(WARM, 0x24)
                }))
                .bg(rgba(if ready {
                    with_alpha(ACCENT, 0x12)
                } else {
                    with_alpha(WARM, 0x0a)
                }))
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(8.0)).rounded_full().bg(rgb(tint))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(with_alpha(BRIGHT, 0xf2)))
                        .child(tr("默认看图")),
                )
                .child(
                    div()
                        .mt(px(2.0))
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(if ready {
                            with_alpha(ACCENT, 0xed)
                        } else {
                            with_alpha(WARM, 0xb8)
                        }))
                        .child(status_line),
                )
                .child(
                    div()
                        .mt(px(3.0))
                        .text_size(px(11.5))
                        .line_height(px(17.0))
                        .text_color(rgba(with_alpha(WARM, 0x88)))
                        .child(detail),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    d2_action_button("settings-set-default-viewer", button_label, true)
                        .on_click(cx.listener(StillApp::set_default_viewer_click)),
                )
                .when(
                    association.default_count > 0 || app.association_guard_enabled,
                    |row| {
                        row.child(
                            d2_action_button(
                                "settings-toggle-association-guard",
                                if app.association_guard_enabled {
                                    tr("暂停防篡改")
                                } else {
                                    tr("恢复防篡改")
                                },
                                false,
                            )
                            .on_click(cx.listener(StillApp::toggle_association_guard_click)),
                        )
                    },
                ),
        );

    let mut recent_card = d2_card(tr("最近文件"), None).flex_1().h(px(400.0)).child(
        div()
            .mt(px(10.0))
            .text_size(px(11.5))
            .line_height(px(17.0))
            .text_color(rgba(with_alpha(ACCENT, 0xb3)))
            .child(tfmt(
                "{} 可用 · 最多 12 项",
                &[("", &(app.session.recent_available()))],
            )),
    );
    if app.session.recent.is_empty() {
        recent_card = recent_card.child(
            div()
                .mt(px(10.0))
                .text_size(px(11.5))
                .line_height(px(18.0))
                .text_color(rgba(with_alpha(WARM, 0x88)))
                .child(tr("还没有打开记录 · 打开或拖入图片后会保存在这里。")),
        );
    } else {
        for (index, path) in app.session.recent.iter().take(6).enumerate() {
            let exists = path.is_file();
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let parent = path
                .parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default();
            let owned = path.clone();
            let row = div()
                .id(SharedString::from(format!("recent-entry-{index}")))
                .w_full()
                .h(px(41.0))
                .border_t_1()
                .border_color(rgba(0xffffff11))
                .rounded(px(8.0))
                .px(px(6.0))
                .flex()
                .items_center()
                .gap(px(9.0))
                .when(exists, |row| {
                    row.cursor_pointer()
                        .hover(|style| style.bg(rgba(TITLEBAR_CONTROL_HOVER_FILL)))
                })
                .child(div().size(px(6.0)).rounded_full().bg(rgb(if exists {
                    ACCENT
                } else {
                    0x8a7770
                })))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(if exists {
                                    with_alpha(WARM, 0xe0)
                                } else {
                                    with_alpha(WARM, 0x88)
                                }))
                                .child(name),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.0))
                                .line_height(px(14.0))
                                .text_color(rgba(if exists {
                                    with_alpha(WARM, 0x88)
                                } else {
                                    0xd99282c0
                                }))
                                .child(if exists {
                                    parent
                                } else {
                                    tfmt("已失效 · {parent}", &[("parent", &parent)])
                                }),
                        ),
                );
            recent_card = recent_card.child(if exists {
                row.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_saved_path_from_settings(owned.clone(), false, window, cx);
                }))
            } else {
                row
            });
        }
        recent_card = recent_card.child(div().mt(px(10.0)).child(
            d2_action_button("settings-clear-recent", tr("清除最近记录"), false).on_click(
                cx.listener(|this, _, _, cx| {
                    this.session.clear_recent();
                    this.persist_session();
                    trace("session_recent_cleared");
                    cx.notify();
                }),
            ),
        ));
    }

    let current = app
        .photos
        .get(app.index)
        .map_or(tr("无"), |spec| spec.file.as_ref());
    let mode = if app.wallpaper_open {
        tr("壁纸")
    } else if app.album_open {
        if app.album_salon.is_some() {
            tr("相册详情")
        } else {
            tr("相册墙")
        }
    } else if app.favorites_only {
        tr("只看收藏")
    } else {
        tr("普通看图")
    };
    let geometry = app
        .session
        .window
        .map(|window| {
            format!(
                "{:.0}×{:.0}{}",
                window.rect.width,
                window.rect.height,
                if window.maximized {
                    tr(" · 最大化")
                } else {
                    ""
                }
            )
        })
        .unwrap_or_else(|| tr("使用默认居中").to_owned());
    let session_card = d2_card(tr("上次会话"), None)
        .flex_1()
        .h(px(400.0))
        .child(
            div()
                .mt(px(12.0))
                .w_full()
                .flex()
                .flex_col()
                .child(d2_value_row(tr("当前照片"), current, tr("只存路径")))
                .child(d2_value_row(
                    tr("当前列表"),
                    tfmt("{} 张", &[("", &(app.paths.len()))]),
                    mode,
                ))
                .child(d2_value_row(
                    tr("相册位置"),
                    if app.album_open {
                        tfmt(
                            "第 {} 页{}",
                            &[
                                ("", &(app.album_wall_page + 1)),
                                (
                                    "",
                                    &(if app.album_salon.is_some() {
                                        tr(" · 详情")
                                    } else {
                                        ""
                                    }),
                                ),
                            ],
                        )
                    } else {
                        tr("未停在相册").to_owned()
                    },
                    tr("自动"),
                ))
                .child(d2_value_row(tr("窗口几何"), geometry, tr("按显示器校验"))),
        )
        .child(
            div()
                .mt_auto()
                .text_size(px(11.5))
                .line_height(px(17.0))
                .text_color(rgba(with_alpha(WARM, 0x88)))
                .child(tr("启动时恢复 · 命令行或“打开方式”的文件优先")),
        );

    let local_card = d2_card(tr("本机数据"), None)
        .flex_1()
        .h(px(400.0))
        .child(
            div()
                .mt(px(12.0))
                .w_full()
                .flex()
                .flex_col()
                .child(d2_value_row(
                    tr("收藏"),
                    tfmt("{} 可用", &[("", &(app.favorites_store.available_count()))]),
                    tfmt("{} 失效", &[("", &(app.favorites_store.missing_count()))]),
                ))
                .child(d2_value_row(
                    tr("会话文件"),
                    "session-v1.txt",
                    tr("原子写入"),
                ))
                .child(d2_value_row(
                    tr("收藏文件"),
                    "favorites-v1.txt",
                    tr("稳定路径"),
                ))
                .child(d2_value_row(tr("偏好"), "settings-v1.txt", tr("版本 1"))),
        )
        .child(div().mt(px(14.0)).child(
            d2_action_button("settings-prune-favorites", tr("清理失效收藏"), false).on_click(
                cx.listener(|this, _, _, cx| {
                    let before = this.favorites_store.missing_count();
                    this.favorites_store.retain_existing();
                    let after = this.favorites_store.missing_count();
                    let removed = before.saturating_sub(after);
                    if let Err(error) = crate::session::save_favorites(&this.favorites_store) {
                        trace(&format!("favorites_save_failed {error}"));
                    }
                    this.persist_session();
                    trace(&format!("favorites_missing_pruned removed={removed}"));
                    cx.notify();
                }),
            ),
        ))
        .child(
            div()
                .mt_auto()
                .text_size(px(11.5))
                .line_height(px(17.0))
                .text_color(rgba(with_alpha(WARM, 0x88)))
                .child(tr("配置位于 %APPDATA%\\STILL · 仅保存本机数据")),
        );

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .px(px(26.0))
        .pt(px(22.0))
        .child(default_card)
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(16.0))
                .child(recent_card)
                .child(session_card)
                .child(local_card),
        )
        .into_any_element()
}
