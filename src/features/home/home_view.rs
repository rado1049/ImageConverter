use crate::app::window_manager::{AuxiliaryWindowKind, AuxiliaryWindows};
use crate::features::home::converter::{
    ConversionOptions, OutputFormat, available_output_path, convert_file, output_path,
};
use crate::features::home::settings::{AppSettings, load_settings, save_settings, settings_path};
use crate::features::info::info_view::InfoView;
use crate::features::log::log_view::{AppLogs, LogView};
use crate::features::update::UpdateView;
use crate::libs::updater::{GitHubRelease, Updater};
use gpui::{
    AppContext, Bounds, Context, MouseButton, StatefulInteractiveElement, Window, WindowBounds,
    WindowKind, WindowOptions, div, img, point, prelude::*, px, rgb, size,
};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;

// Rufus風のクリーンでコンパクトなWindowsユーティリティ配色
const BG_WINDOW: u32 = 0xf0f0f0;
const BG_SURFACE: u32 = 0xffffff;
const BG_CONTROL: u32 = 0xf9f9f9;
const BG_CONTROL_HOVER: u32 = 0xe5f1fb;
const BG_SUBTLE: u32 = 0xf5f5f5;
const BORDER: u32 = 0xc8c8c8;
const BORDER_ACCENT: u32 = 0x0078d4;
const ACCENT: u32 = 0x0078d4;
const ACCENT_HOVER: u32 = 0x006cbe;
const PROGRESS_GREEN: u32 = 0x06b025;
const PROGRESS_TRACK: u32 = 0xe6e6e6;
const TEXT_PRIMARY: u32 = 0x1a1a1a;
const TEXT_MUTED: u32 = 0x5c5c5c;
const TEXT_ON_ACCENT: u32 = 0xffffff;

pub struct HomeView {
    files: Vec<PathBuf>,
    output_dir: Option<PathBuf>,
    name_template: String,
    format: OutputFormat,
    jpeg_quality: u8,
    png_compression: u8,
    gif_colors: usize,
    ico_sizes: Vec<u16>,
    settings_path: PathBuf,
    completed: usize,
    is_converting: bool,
    is_checking_update: bool,
}

impl HomeView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let settings_path = settings_path();
        let (settings, warning) = load_settings(&settings_path);
        cx.update_global(|logs: &mut AppLogs, _| {
            logs.push(format!("設定ファイル: {}", settings_path.display()));
            logs.push("変換する画像を選択してください。".to_string());
            if let Some(warning) = warning {
                logs.push(warning);
            }
        });
        let output_dir = if settings.custom_output_dir {
            settings
                .output_dir
                .filter(|path| !path.trim().is_empty())
                .map(PathBuf::from)
        } else {
            None
        };
        Self {
            files: Vec::new(),
            output_dir,
            name_template: settings.name_template,
            format: settings.format,
            jpeg_quality: settings.jpeg_quality.clamp(1, 100),
            png_compression: settings.png_compression.min(9),
            gif_colors: match settings.gif_colors {
                16 | 32 | 64 | 128 | 256 => settings.gif_colors,
                _ => 256,
            },
            ico_sizes: settings
                .ico_sizes
                .into_iter()
                .filter(|size| [16, 24, 32, 48, 64, 128, 256].contains(size))
                .collect(),
            settings_path,
            completed: 0,
            is_converting: false,
            is_checking_update: false,
        }
    }

    fn persist_settings(&mut self, cx: &mut Context<Self>) {
        let settings = AppSettings {
            format: self.format,
            output_dir: self
                .output_dir
                .as_ref()
                .map(|path| path.display().to_string()),
            custom_output_dir: self.output_dir.is_some(),
            name_template: self.name_template.clone(),
            jpeg_quality: self.jpeg_quality,
            png_compression: self.png_compression,
            gif_colors: self.gif_colors,
            ico_sizes: self.ico_sizes.clone(),
        };
        if let Err(error) = save_settings(&self.settings_path, &settings) {
            self.log(format!("設定を保存できませんでした: {error}"), cx);
        }
    }

    fn log(&self, message: String, cx: &mut Context<Self>) {
        cx.update_global(|logs: &mut AppLogs, _| logs.push(message));
    }

    fn add_files(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_converting {
            self.log("変換中はファイルを変更できません。".to_string(), cx);
            cx.notify();
            return;
        }
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter(
                "画像ファイル",
                &["jpg", "jpeg", "png", "gif", "ico", "webp", "bmp", "tiff"],
            )
            .pick_files()
        {
            for path in paths {
                if !self.files.contains(&path) {
                    self.files.push(path);
                }
            }
            self.completed = 0;
            self.log(
                format!("{} 個のファイルを選択しました。", self.files.len()),
                cx,
            );
        }
        cx.notify();
    }

    fn clear_files(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_converting {
            self.log("変換中はファイル一覧を変更できません。".to_string(), cx);
            cx.notify();
            return;
        }
        self.files.clear();
        self.completed = 0;
        self.log("ファイル一覧をクリアしました。".to_string(), cx);
        cx.notify();
    }

    fn choose_output_dir(
        &mut self,
        _: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = rfd::FileDialog::new().pick_folder() {
            self.output_dir = Some(path.clone());
            self.persist_settings(cx);
            self.log(format!("出力先: {}", path.display()), cx);
        }
        cx.notify();
    }

    fn use_source_folder(
        &mut self,
        _: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.output_dir = None;
        self.persist_settings(cx);
        self.log("各画像と同じフォルダを出力先にします。".to_string(), cx);
        cx.notify();
    }

    fn choose_name_template(
        &mut self,
        _: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let suggested_name = self
            .files
            .first()
            .and_then(|path| path.file_stem())
            .and_then(|name| name.to_str())
            .unwrap_or("{name}");
        let mut dialog = rfd::FileDialog::new()
            .set_file_name(format!("{suggested_name}.{}", self.format.extension()));
        if let Some(directory) = &self.output_dir {
            dialog = dialog.set_directory(directory);
        } else if let Some(directory) = self.files.first().and_then(|path| path.parent()) {
            dialog = dialog.set_directory(directory);
        }
        if let Some(path) = dialog.save_file() {
            if let Some(parent) = path.parent() {
                self.output_dir = Some(parent.to_path_buf());
            }
            if let Some(stem) = path.file_stem().and_then(|name| name.to_str()) {
                self.name_template = stem.to_string();
                self.persist_settings(cx);
                self.log(format!("出力名テンプレート: {stem}"), cx);
            }
        }
        cx.notify();
    }

    fn set_format(&mut self, format: OutputFormat, cx: &mut Context<Self>) {
        self.format = format;
        self.log(
            format!("変換形式を .{} に変更しました。", format.extension()),
            cx,
        );
        self.persist_settings(cx);
        cx.notify();
    }

    fn cycle_jpeg_quality(
        &mut self,
        _: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jpeg_quality = if self.jpeg_quality >= 95 {
            60
        } else {
            self.jpeg_quality + 5
        };
        self.persist_settings(cx);
        cx.notify();
    }

    fn cycle_png_compression(
        &mut self,
        _: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.png_compression = (self.png_compression + 2) % 10;
        self.persist_settings(cx);
        cx.notify();
    }

    fn cycle_gif_colors(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.gif_colors = match self.gif_colors {
            16 => 32,
            32 => 64,
            64 => 128,
            128 => 256,
            _ => 16,
        };
        self.persist_settings(cx);
        cx.notify();
    }

    fn toggle_ico_size(&mut self, size: u16, cx: &mut Context<Self>) {
        if let Some(index) = self.ico_sizes.iter().position(|selected| *selected == size) {
            self.ico_sizes.remove(index);
        } else {
            self.ico_sizes.push(size);
            self.ico_sizes.sort_unstable();
        }
        self.persist_settings(cx);
        cx.notify();
    }

    fn start_conversion(&mut self, cx: &mut Context<Self>) {
        if self.files.is_empty() {
            self.log("先に変換する画像を選択してください。".to_string(), cx);
            cx.notify();
            return;
        }
        if self.format == OutputFormat::Ico && self.ico_sizes.is_empty() {
            self.log("ICOのサイズを1つ以上選択してください。".to_string(), cx);
            cx.notify();
            return;
        }

        let files = self.files.clone();
        let output_dir = self.output_dir.clone();
        let template = self.name_template.clone();
        let options = ConversionOptions {
            format: self.format,
            jpeg_quality: self.jpeg_quality,
            png_compression: self.png_compression,
            gif_colors: self.gif_colors,
            ico_sizes: self.ico_sizes.clone(),
        };

        self.completed = 0;
        self.is_converting = true;
        self.log(format!("{} 個の画像を変換します。", files.len()), cx);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let total = files.len();
            for (index, input) in files.into_iter().enumerate() {
                let destination = output_dir
                    .clone()
                    .or_else(|| input.parent().map(PathBuf::from))
                    .unwrap_or_else(|| PathBuf::from("."));
                let output = available_output_path(&output_path(
                    &input,
                    &destination,
                    &template,
                    options.format,
                    index,
                    total,
                ));
                let conversion_options = ConversionOptions {
                    format: options.format,
                    jpeg_quality: options.jpeg_quality,
                    png_compression: options.png_compression,
                    gif_colors: options.gif_colors,
                    ico_sizes: options.ico_sizes.clone(),
                };
                let conversion_output = output.clone();
                let conversion =
                    cx.background_executor()
                        .spawn(async move {
                            convert_file(&input, &conversion_output, &conversion_options)
                        })
                        .await;

                let _ = this.update(cx, |view, cx| {
                    view.completed += 1;
                    match conversion {
                        Ok(()) => view.log(format!("変換完了: {}", output.display()), cx),
                        Err(error) => {
                            view.log(format!("変換失敗: {} ({error})", output.display()), cx)
                        }
                    }
                    cx.notify();
                });
            }

            let _ = this.update(cx, |view, cx| {
                view.is_converting = false;
                view.log("すべての変換処理が終了しました。".to_string(), cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn check_for_updates(
        &mut self,
        _: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_checking_update {
            return;
        }
        self.is_checking_update = true;
        self.log("GitHubで更新を確認しています...".to_string(), cx);
        cx.notify();
        let update_window_bounds = WindowBounds::centered(size(px(360.), px(190.)), cx);

        let (tx, rx) = mpsc::channel::<Result<Option<GitHubRelease>, String>>();
        thread::spawn(move || {
            let updater = Updater::load_or_init(Updater::config_path());
            let result = if updater.config.github.owner == "your-username"
                || updater.config.github.repo == "your-repo"
            {
                Err("updater.toml の GitHub owner / repo が未設定です。".to_string())
            } else {
                tokio::runtime::Runtime::new()
                    .map_err(|error| error.to_string())
                    .and_then(|runtime| {
                        runtime
                            .block_on(updater.check_for_update())
                            .map_err(|error| error.to_string())
                    })
            };
            let _ = tx.send(result);
        });

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    rx.recv()
                        .unwrap_or_else(|_| Err("更新確認処理に接続できませんでした。".to_string()))
                })
                .await;
            let (release_to_open, check_error, log_message) = match result {
                Ok(Some(release)) => {
                    let message =
                        format!("新しいバージョン {} が見つかりました。", release.tag_name);
                    (Some(release), None, message)
                }
                Ok(None) => (None, None, "利用可能な更新はありません。".to_string()),
                Err(error) => {
                    let message = format!("更新確認に失敗しました: {error}");
                    (None, Some(message.clone()), message)
                }
            };
            let _ = this.update(cx, |view, cx| {
                view.is_checking_update = false;
                view.log(log_message, cx);
                cx.notify();
            });
            match cx.open_window(
                WindowOptions {
                    window_bounds: Some(update_window_bounds),
                    kind: WindowKind::Normal,
                    is_resizable: false,
                    ..WindowOptions::default()
                },
                |_window, cx| cx.new(|_| UpdateView::new(release_to_open, check_error)),
            ) {
                Ok(handle) => {
                    if let Err(error) = cx.update_global(|windows: &mut AuxiliaryWindows, _| {
                        windows.register(AuxiliaryWindowKind::Update, handle.into());
                    }) {
                        eprintln!("更新ウィンドウを登録できませんでした: {error}");
                    }
                }
                Err(error) => {
                    let _ = cx.update_global(|logs: &mut AppLogs, _| {
                        logs.push(format!("更新ダイアログを開けませんでした: {error}"));
                    });
                }
            }
        })
        .detach();
    }

    fn open_app_info(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if cx.update_global(|windows: &mut AuxiliaryWindows, cx| {
            windows.activate_if_open(AuxiliaryWindowKind::Info, cx)
        }) {
            return;
        }
        let bounds = WindowBounds::centered(size(px(320.), px(170.)), cx);
        match cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                kind: WindowKind::Normal,
                is_resizable: false,
                ..WindowOptions::default()
            },
            |_window, cx| cx.new(|_| InfoView::new()),
        ) {
            Ok(handle) => {
                cx.update_global(|windows: &mut AuxiliaryWindows, _| {
                    windows.register(AuxiliaryWindowKind::Info, handle.into());
                });
            }
            Err(error) => self.log(format!("アプリ情報を開けませんでした: {error}"), cx),
        }
    }

    fn open_log_window(
        &mut self,
        _: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.update_global(|windows: &mut AuxiliaryWindows, cx| {
            windows.activate_if_open(AuxiliaryWindowKind::Log, cx)
        }) {
            return;
        }
        let main = window.bounds();
        let log_size = size(px(450.), px(670.));
        let display = cx
            .primary_display()
            .map(|display| display.bounds())
            .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.))));
        let display_right = display.origin.x + display.size.width;
        let right = main.origin.x + main.size.width;
        let x = if right + log_size.width <= display_right {
            right
        } else {
            (main.origin.x - log_size.width).max(display.origin.x)
        };
        let y = main
            .origin
            .y
            .max(display.origin.y)
            .min(display.origin.y + display.size.height - log_size.height);
        let bounds = WindowBounds::Windowed(Bounds::new(point(x, y), log_size));
        match cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                window_min_size: Some(log_size),
                kind: WindowKind::Normal,
                ..WindowOptions::default()
            },
            |_window, cx| cx.new(LogView::new),
        ) {
            Ok(handle) => {
                cx.update_global(|windows: &mut AuxiliaryWindows, _| {
                    windows.register(AuxiliaryWindowKind::Log, handle.into());
                });
            }
            Err(error) => self.log(format!("ログウィンドウを開けませんでした: {error}"), cx),
        }
    }

    fn close_window(&mut self, _: &gpui::MouseUpEvent, window: &mut Window, _: &mut Context<Self>) {
        window.remove_window();
    }

    // Rufusのグループボックス風セクション
    fn render_group(title: &str, content: impl IntoElement) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .px_2p5()
            .py_2()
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
                    .border_color(rgb(PROGRESS_TRACK))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(title.to_string()),
                    ),
            )
            .child(content)
    }

    // フォーム行（左ラベル + 右コントロール）
    fn form_row(label: &str, control: impl IntoElement) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_MUTED))
                    .child(label.to_string()),
            )
            .child(control)
    }

    // Rufus風のフラットで輪郭のあるユーティリティボタン
    fn utility_button(
        label: impl Into<gpui::SharedString>,
        primary: bool,
        on_click: impl Fn(&gpui::MouseUpEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        let (bg, hover_bg, border, text) = if primary {
            (ACCENT, ACCENT_HOVER, BORDER_ACCENT, TEXT_ON_ACCENT)
        } else {
            (BG_CONTROL, BG_CONTROL_HOVER, BORDER, TEXT_PRIMARY)
        };
        div()
            .flex()
            .items_center()
            .justify_center()
            .px_2p5()
            .py_1()
            .rounded_sm()
            .bg(rgb(bg))
            .hover(|style| style.bg(rgb(hover_bg)).border_color(rgb(BORDER_ACCENT)))
            .border_1()
            .border_color(rgb(border))
            .text_xs()
            .text_color(rgb(text))
            .cursor_pointer()
            .child(label.into())
            .on_mouse_up(MouseButton::Left, on_click)
    }

    // フッターバー用ボタン
    fn footer_button(
        label: &'static str,
        primary: bool,
        on_click: impl Fn(&gpui::MouseUpEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        let (bg, hover_bg, border, text) = if primary {
            (ACCENT, ACCENT_HOVER, BORDER_ACCENT, TEXT_ON_ACCENT)
        } else {
            (BG_CONTROL, BG_CONTROL_HOVER, BORDER, TEXT_PRIMARY)
        };
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .px_1()
            .py_1p5()
            .rounded_sm()
            .bg(rgb(bg))
            .hover(|style| style.bg(rgb(hover_bg)).border_color(rgb(BORDER_ACCENT)))
            .border_1()
            .border_color(rgb(border))
            .text_xs()
            .font_weight(if primary {
                gpui::FontWeight::SEMIBOLD
            } else {
                gpui::FontWeight::NORMAL
            })
            .text_color(rgb(text))
            .cursor_pointer()
            .child(label)
            .on_mouse_up(MouseButton::Left, on_click)
    }

    fn footer_icon_button(
        icon: &'static str,
        on_click: impl Fn(&gpui::MouseUpEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .h(px(30.))
            .rounded_sm()
            .bg(rgb(BG_CONTROL))
            .hover(|style| {
                style
                    .bg(rgb(BG_CONTROL_HOVER))
                    .border_color(rgb(BORDER_ACCENT))
            })
            .border_1()
            .border_color(rgb(BORDER))
            .cursor_pointer()
            .child(div().w(px(18.)).h(px(18.)).child(img(icon).size_full()))
            .on_mouse_up(MouseButton::Left, on_click)
    }
}

impl Render for HomeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let progress = if self.files.is_empty() {
            0.0
        } else {
            (self.completed as f32 / self.files.len() as f32).clamp(0.0, 1.0)
        };
        let percent = (progress * 100.0).round() as u32;
        let status_text = if self.is_converting {
            format!("変換中... ({} / {} 件)", self.completed, self.files.len())
        } else if self.files.is_empty() {
            "準備完了".to_string()
        } else if self.completed > 0 && self.completed == self.files.len() {
            format!("完了 ({} / {} 件)", self.completed, self.files.len())
        } else {
            format!("待機中 ({} 件選択済み)", self.files.len())
        };

        let files_box = if self.files.is_empty() {
            div()
                .px_2()
                .py_1p5()
                .rounded_sm()
                .bg(rgb(BG_SUBTLE))
                .border_1()
                .border_color(rgb(BORDER))
                .text_xs()
                .text_color(rgb(TEXT_MUTED))
                .child("ファイル未選択（「選択...」から画像を追加）")
                .into_any_element()
        } else {
            div()
                .id("input-files-scroll")
                .flex()
                .flex_col()
                .max_h(px(88.))
                .rounded_sm()
                .bg(rgb(BG_SUBTLE))
                .border_1()
                .border_color(rgb(BORDER))
                .overflow_y_scroll()
                .children(self.files.iter().enumerate().map(|(idx, path)| {
                    let filename = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("不明なファイル");
                    let parent = path.parent().and_then(|dir| dir.to_str()).unwrap_or("");
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .bg(rgb(if idx % 2 == 0 { BG_SURFACE } else { BG_SUBTLE }))
                        .border_b_1()
                        .border_color(rgb(PROGRESS_TRACK))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(TEXT_PRIMARY))
                                .child(filename.to_string()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(TEXT_MUTED))
                                .child(parent.to_string()),
                        )
                }))
                .into_any_element()
        };

        let output_dir = self
            .output_dir
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "各画像の元フォルダ".to_string());
        let suggested_name = self
            .files
            .first()
            .and_then(|path| path.file_stem())
            .and_then(|name| name.to_str())
            .unwrap_or("元ファイル名");
        let preview_name = if self.name_template.contains("{name}") {
            self.name_template.replace("{name}", suggested_name)
        } else {
            self.name_template.clone()
        };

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
                    .id("main-content-scroll")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .overflow_y_scroll()
                    // 1. 入力ファイル
                    .child(Self::render_group(
                        "入力ファイル",
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(TEXT_MUTED))
                                            .child(format!("対象: {} 件", self.files.len())),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap_1()
                                            .child(Self::utility_button(
                                                "選択...",
                                                true,
                                                cx.listener(Self::add_files),
                                            ))
                                            .child(Self::utility_button(
                                                "クリア",
                                                false,
                                                cx.listener(Self::clear_files),
                                            )),
                                    ),
                            )
                            .child(files_box),
                    ))
                    // 2. 保存先・ファイル名
                    .child(Self::render_group(
                        "保存先・ファイル名",
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .px_2()
                                            .py_1()
                                            .rounded_sm()
                                            .bg(rgb(BG_SUBTLE))
                                            .border_1()
                                            .border_color(rgb(BORDER))
                                            .text_xs()
                                            .text_color(rgb(TEXT_PRIMARY))
                                            .child(output_dir),
                                    )
                                    .child(Self::utility_button(
                                        "参照...",
                                        false,
                                        cx.listener(Self::choose_output_dir),
                                    ))
                                    .child(Self::utility_button(
                                        "元フォルダ",
                                        false,
                                        cx.listener(Self::use_source_folder),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .px_2()
                                            .py_1()
                                            .rounded_sm()
                                            .bg(rgb(BG_SUBTLE))
                                            .border_1()
                                            .border_color(rgb(BORDER))
                                            .text_xs()
                                            .text_color(rgb(TEXT_PRIMARY))
                                            .child(format!(
                                                "{preview_name}.{}",
                                                self.format.extension()
                                            )),
                                    )
                                    .child(Self::utility_button(
                                        "出力名...",
                                        false,
                                        cx.listener(Self::choose_name_template),
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_MUTED))
                                    .child("※ {name} は各画像の元ファイル名に置換"),
                            ),
                    ))
                    // 3. 出力形式
                    .child(Self::render_group(
                        "出力形式",
                        div()
                            .flex()
                            .gap_1()
                            .children(OutputFormat::ALL.into_iter().map(|format| {
                                let active = self.format == format;
                                div()
                                    .flex_1()
                                    .flex()
                                    .justify_center()
                                    .items_center()
                                    .px_1()
                                    .py_1()
                                    .rounded_sm()
                                    .bg(rgb(if active { ACCENT } else { BG_CONTROL }))
                                    .hover(|style| {
                                        style
                                            .bg(rgb(if active {
                                                ACCENT_HOVER
                                            } else {
                                                BG_CONTROL_HOVER
                                            }))
                                            .border_color(rgb(BORDER_ACCENT))
                                    })
                                    .border_1()
                                    .border_color(rgb(if active { BORDER_ACCENT } else { BORDER }))
                                    .text_color(rgb(if active {
                                        TEXT_ON_ACCENT
                                    } else {
                                        TEXT_PRIMARY
                                    }))
                                    .text_xs()
                                    .font_weight(if active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .cursor_pointer()
                                    .child(format.extension().to_uppercase())
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(move |view, _, _, cx| {
                                            view.set_format(format, cx)
                                        }),
                                    )
                            })),
                    ))
                    // 4. フォーマット詳細オプション
                    .child(Self::render_group(
                        "変換オプション",
                        match self.format {
                            OutputFormat::Jpeg => Self::form_row(
                                "JPEG 品質（クリックで切替）",
                                Self::utility_button(
                                    format!("{} %", self.jpeg_quality),
                                    false,
                                    cx.listener(Self::cycle_jpeg_quality),
                                ),
                            )
                            .into_any_element(),
                            OutputFormat::Png => Self::form_row(
                                "PNG 圧縮レベル（クリックで切替）",
                                Self::utility_button(
                                    format!("{} / 9", self.png_compression),
                                    false,
                                    cx.listener(Self::cycle_png_compression),
                                ),
                            )
                            .into_any_element(),
                            OutputFormat::Gif => Self::form_row(
                                "GIF 最大色数（クリックで切替）",
                                Self::utility_button(
                                    format!("{} 色", self.gif_colors),
                                    false,
                                    cx.listener(Self::cycle_gif_colors),
                                ),
                            )
                            .into_any_element(),
                            OutputFormat::Ico => div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(TEXT_MUTED))
                                        .child("ICO 収録サイズ（複数選択可）"),
                                )
                                .child(div().flex().flex_wrap().gap_1().children(
                                    [16u16, 24, 32, 48, 64, 128, 256].into_iter().map(|size| {
                                        let selected = self.ico_sizes.contains(&size);
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(rgb(if selected { ACCENT } else { BG_CONTROL }))
                                            .hover(|style| style.border_color(rgb(BORDER_ACCENT)))
                                            .border_1()
                                            .border_color(rgb(if selected {
                                                BORDER_ACCENT
                                            } else {
                                                BORDER
                                            }))
                                            .text_xs()
                                            .text_color(rgb(if selected {
                                                TEXT_ON_ACCENT
                                            } else {
                                                TEXT_PRIMARY
                                            }))
                                            .cursor_pointer()
                                            .child(format!("{size}"))
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(move |view, _, _, cx| {
                                                    view.toggle_ico_size(size, cx)
                                                }),
                                            )
                                    }),
                                ))
                                .into_any_element(),
                            OutputFormat::Webp => Self::form_row(
                                "エンコード方式",
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child("ロスレス（無劣化）"),
                            )
                            .into_any_element(),
                        },
                    ))
                    // 5. ステータス / 進捗（Rufus風の緑プログレスバー）
                    .child(Self::render_group(
                        "ステータス",
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(TEXT_PRIMARY))
                                            .child(status_text),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(TEXT_MUTED))
                                            .child(format!("{percent}%")),
                                    ),
                            )
                            .child(
                                div()
                                    .h(px(14.))
                                    .w_full()
                                    .rounded_sm()
                                    .bg(rgb(PROGRESS_TRACK))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(gpui::relative(progress))
                                            .bg(rgb(PROGRESS_GREEN)),
                                    ),
                            ),
                    )),
            )
            // 下部ツール・実行バー
            .child(
                div()
                    .flex()
                    .gap_1()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(Self::footer_icon_button(
                        "icon/update.png",
                        cx.listener(Self::check_for_updates),
                    ))
                    .child(Self::footer_icon_button(
                        "icon/Information.png",
                        cx.listener(Self::open_app_info),
                    ))
                    .child(Self::footer_icon_button(
                        "icon/document.png",
                        cx.listener(Self::open_log_window),
                    ))
                    .child(Self::footer_button(
                        if self.is_converting {
                            "変換中"
                        } else {
                            "開始"
                        },
                        true,
                        cx.listener(|view, _, _, cx| {
                            if !view.is_converting {
                                view.start_conversion(cx);
                            }
                        }),
                    ))
                    .child(Self::footer_button(
                        "閉じる",
                        false,
                        cx.listener(Self::close_window),
                    )),
            )
    }
}
