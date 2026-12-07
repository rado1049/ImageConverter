use gpui::{MouseButton, Window, div, prelude::*, rgb};

const BG_WINDOW: u32 = 0xf0f0f0;
const BG_SURFACE: u32 = 0xffffff;
const BG_CONTROL: u32 = 0xf9f9f9;
const BG_CONTROL_HOVER: u32 = 0xe5f1fb;
const BORDER: u32 = 0xc8c8c8;
const BORDER_ACCENT: u32 = 0x0078d4;
const ACCENT: u32 = 0x0078d4;
const TEXT_PRIMARY: u32 = 0x1a1a1a;
const TEXT_MUTED: u32 = 0x5c5c5c;

pub struct InfoView;

impl InfoView {
    pub fn new() -> Self {
        Self
    }
}

impl Render for InfoView {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .justify_between()
            .gap_2()
            .p_2p5()
            .size_full()
            .bg(rgb(BG_WINDOW))
            .text_color(rgb(TEXT_PRIMARY))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .p_2p5()
                    .rounded_sm()
                    .bg(rgb(BG_SURFACE))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pb_1()
                            .border_b_1()
                            .border_color(rgb(0xe6e6e6))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(ACCENT))
                                    .child("Image Converter"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_MUTED))
                                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_PRIMARY))
                            .child("コンパクト画像フォーマット変換ユーティリティ"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_MUTED))
                            .child("対応形式: JPG / PNG / GIF / ICO / WebP"),
                    ),
            )
            .child(
                div().flex().justify_end().child(
                    div()
                        .px_4()
                        .py_1()
                        .rounded_sm()
                        .bg(rgb(BG_CONTROL))
                        .hover(|style| {
                            style
                                .bg(rgb(BG_CONTROL_HOVER))
                                .border_color(rgb(BORDER_ACCENT))
                        })
                        .border_1()
                        .border_color(rgb(BORDER))
                        .text_xs()
                        .text_color(rgb(TEXT_PRIMARY))
                        .cursor_pointer()
                        .child("OK")
                        .on_mouse_up(MouseButton::Left, |_, window, _| {
                            window.remove_window();
                        }),
                ),
            )
    }
}
