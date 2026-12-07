use crate::features::log::log_view::AppLogs;
use crate::libs::updater::{GitHubRelease, Updater};
use gpui::{Context, MouseButton, Window, div, prelude::*, rgb};
use std::sync::mpsc;
use std::thread;

const BG_WINDOW: u32 = 0xf0f0f0;
const BG_SURFACE: u32 = 0xffffff;
const BG_CONTROL: u32 = 0xf9f9f9;
const BG_CONTROL_HOVER: u32 = 0xe5f1fb;
const BORDER: u32 = 0xc8c8c8;
const BORDER_ACCENT: u32 = 0x0078d4;
const ACCENT: u32 = 0x0078d4;
const ACCENT_HOVER: u32 = 0x006cbe;
const TEXT_PRIMARY: u32 = 0x1a1a1a;
const TEXT_MUTED: u32 = 0x5c5c5c;
const TEXT_ON_ACCENT: u32 = 0xffffff;

pub struct UpdateView {
    release: Option<GitHubRelease>,
    check_error: Option<String>,
    is_applying: bool,
    status: Option<String>,
}

impl UpdateView {
    pub fn new(release: Option<GitHubRelease>, check_error: Option<String>) -> Self {
        Self {
            release,
            check_error,
            is_applying: false,
            status: None,
        }
    }

    fn apply_update(
        &mut self,
        _event: &gpui::MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying {
            return;
        }
        let Some(release) = self.release.clone() else {
            self.status = Some("更新情報を取得できませんでした。".to_string());
            cx.notify();
            return;
        };
        self.is_applying = true;
        self.status = Some("更新をダウンロードして適用しています...".to_string());
        cx.notify();

        let (tx, rx) = mpsc::channel::<Result<bool, String>>();
        thread::spawn(move || {
            let result = tokio::runtime::Runtime::new()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    let mut updater = Updater::load_or_init(Updater::config_path());
                    runtime
                        .block_on(updater.apply_update(&release, |_, _| false))
                        .map_err(|error| error.to_string())
                });
            let _ = tx.send(result);
        });

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    rx.recv()
                        .unwrap_or_else(|_| Err("更新処理から応答がありません。".to_string()))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.is_applying = false;
                match result {
                    Ok(true) => {
                        view.status =
                            Some("更新を適用しました。ウィンドウを閉じてください。".to_string());
                        cx.update_global(|logs: &mut AppLogs, _| {
                            logs.push("更新を適用しました。".to_string());
                        });
                    }
                    Ok(false) => {
                        let message = "更新は適用されませんでした。".to_string();
                        view.status = Some(message.clone());
                        cx.update_global(|logs: &mut AppLogs, _| logs.push(message));
                    }
                    Err(error) => {
                        view.status = Some(format!("更新に失敗しました: {error}"));
                        cx.update_global(|logs: &mut AppLogs, _| {
                            logs.push(format!("更新に失敗しました: {error}"));
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn decline_update(
        &mut self,
        _event: &gpui::MouseUpEvent,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if !self.is_applying {
            window.remove_window();
        }
    }
}

impl Render for UpdateView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_update_available = self.release.is_some();
        let version = self
            .release
            .as_ref()
            .map(|release| release.tag_name.as_str());
        let message = if let Some(error) = &self.check_error {
            error.clone()
        } else {
            version.map_or_else(
                || "利用可能な更新はありません。".to_string(),
                |version| format!("{version} が見つかりました。更新しますか？"),
            )
        };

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
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(ACCENT))
                                    .child("ソフトウェア更新"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_MUTED))
                                    .child(version.unwrap_or("").to_string()),
                            ),
                    )
                    .child(div().text_xs().text_color(rgb(TEXT_PRIMARY)).child(message)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_MUTED))
                    .child(self.status.clone().unwrap_or_default()),
            )
            .child(if is_update_available {
                div()
                    .flex()
                    .justify_end()
                    .gap_1p5()
                    .child(
                        div()
                            .px_3()
                            .py_1()
                            .rounded_sm()
                            .bg(rgb(ACCENT))
                            .hover(|style| {
                                style.bg(rgb(ACCENT_HOVER)).border_color(rgb(BORDER_ACCENT))
                            })
                            .border_1()
                            .border_color(rgb(BORDER_ACCENT))
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_ON_ACCENT))
                            .cursor_pointer()
                            .child(if self.is_applying {
                                "適用中..."
                            } else {
                                "更新する"
                            })
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::apply_update)),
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
                            .child("キャンセル")
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::decline_update)),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .justify_end()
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
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::decline_update)),
                    )
                    .into_any_element()
            })
    }
}
