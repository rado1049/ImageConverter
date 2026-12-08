use gpui::{
    Context, MouseButton, SharedString, StatefulInteractiveElement, Window, div, prelude::*, rgb,
};
use std::collections::VecDeque;

const BG_WINDOW: u32 = 0xf0f0f0;
const BG_SURFACE: u32 = 0xffffff;
const BG_SUBTLE: u32 = 0xf7f7f7;
const BG_CONTROL: u32 = 0xf9f9f9;
const BG_CONTROL_HOVER: u32 = 0xe5f1fb;
const BORDER: u32 = 0xc8c8c8;
const BORDER_ACCENT: u32 = 0x0078d4;
const TEXT_PRIMARY: u32 = 0x1a1a1a;
const TEXT_MUTED: u32 = 0x5c5c5c;

pub struct AppLogs {
    entries: VecDeque<SharedString>,
}

impl AppLogs {
    pub fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    pub fn push(&mut self, entry: String) {
        self.entries.push_back(entry.into());
        if self.entries.len() > 500 {
            self.entries.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

impl gpui::Global for AppLogs {}

pub struct LogView {
    entries: VecDeque<SharedString>,
    _subscription: gpui::Subscription,
}

impl LogView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let entries = cx.global::<AppLogs>().entries.clone();
        let subscription = cx.observe_global::<AppLogs>(|view, cx| {
            view.entries = cx.global::<AppLogs>().entries.clone();
            cx.notify();
        });
        Self {
            entries,
            _subscription: subscription,
        }
    }

    fn clear_logs(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.update_global(|logs: &mut AppLogs, _| logs.clear());
    }
}

impl Render for LogView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_2p5()
            .size_full()
            .bg(rgb(BG_WINDOW))
            .text_color(rgb(TEXT_PRIMARY))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(format!("実行ログ ({} 件)", self.entries.len())),
                    )
                    .child(
                        div()
                            .px_2p5()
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
                            .child("ログをクリア")
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::clear_logs)),
                    ),
            )
            .child(
                div()
                    .id("log-window-scroll")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .p_1p5()
                    .rounded_sm()
                    .bg(rgb(BG_SURFACE))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .overflow_y_scroll()
                    .children(self.entries.iter().enumerate().map(|(idx, entry)| {
                        div()
                            .px_1p5()
                            .py_0p5()
                            .bg(rgb(if idx % 2 == 0 { BG_SURFACE } else { BG_SUBTLE }))
                            .text_xs()
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(entry.clone())
                    })),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_MUTED))
                            .child("最大 500 件まで保持"),
                    )
                    .child(
                        div()
                            .px_3()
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
                            .child("閉じる")
                            .on_mouse_up(MouseButton::Left, |_, window, _| {
                                window.remove_window();
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_latest_500_entries_in_order() {
        let mut logs = AppLogs::new();
        for index in 0..501 {
            logs.push(index.to_string());
        }

        assert_eq!(logs.entries.len(), 500);
        assert_eq!(logs.entries.front().unwrap().to_string(), "1");
        assert_eq!(logs.entries.back().unwrap().to_string(), "500");
    }
}
