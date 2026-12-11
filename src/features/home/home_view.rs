use crate::app::window_manager::{AuxiliaryWindowKind, AuxiliaryWindows};
use crate::features::crop::CropView;
use crate::features::home::converter::{
    ConversionOptions, CropOptions, OutputFormat, ResizeOptions, available_output_path,
    convert_file, output_path,
};
use crate::features::home::settings::{AppSettings, load_settings, save_settings, settings_path};
use crate::features::info::info_view::InfoView;
use crate::features::log::log_view::{AppLogs, LogView};
use crate::features::update::UpdateView;
use crate::libs::updater::{GitHubRelease, Updater};
use gpui::{
    AppContext, Bounds, Context, FocusHandle, MouseButton, StatefulInteractiveElement, Window,
    WindowBounds, WindowKind, WindowOptions, div, img, point, prelude::*, px, rgb, size,
};
use image::GenericImageView;
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;

#[derive(Clone, Copy, PartialEq, Eq)]
enum GeometryField {
    OutputWidth,
    OutputHeight,
}

fn format_file_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn conversion_weight(dimensions: Option<(u32, u32)>, size: Option<u64>) -> f64 {
    if let Some((width, height)) = dimensions {
        let pixels = u64::from(width).saturating_mul(u64::from(height));
        if pixels > 0 {
            return pixels as f64;
        }
    }
    size.unwrap_or(1) as f64
}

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
    file_sizes: Vec<Option<u64>>,
    file_dimensions: Vec<Option<(u32, u32)>>,
    output_dir: Option<PathBuf>,
    name_template: String,
    format: OutputFormat,
    jpeg_quality: u8,
    png_compression: u8,
    gif_colors: usize,
    ico_sizes: Vec<u16>,
    crop_x: u32,
    crop_y: u32,
    crop_width: u32,
    crop_height: u32,
    output_width: u32,
    output_height: u32,
    dimension_focus: FocusHandle,
    active_dimension: Option<GeometryField>,
    dimension_input: String,
    replace_dimension_on_input: bool,
    settings_path: PathBuf,
    completed: usize,
    current_progress: f32,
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
        let view = Self {
            files: Vec::new(),
            file_sizes: Vec::new(),
            file_dimensions: Vec::new(),
            output_dir,
            name_template: "{name}".to_string(),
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
            crop_x: 0,
            crop_y: 0,
            crop_width: 0,
            crop_height: 0,
            output_width: 0,
            output_height: 0,
            dimension_focus: cx.focus_handle(),
            active_dimension: None,
            dimension_input: String::new(),
            replace_dimension_on_input: false,
            settings_path,
            completed: 0,
            current_progress: 0.0,
            is_converting: false,
            is_checking_update: false,
        };
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |view, cx| view.begin_update_check(cx, true));
        })
        .detach();
        view
    }

    fn persist_settings(&mut self, cx: &mut Context<Self>) {
        let settings = AppSettings {
            format: self.format,
            output_dir: self
                .output_dir
                .as_ref()
                .map(|path| path.display().to_string()),
            custom_output_dir: self.output_dir.is_some(),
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
            let previous_file_count = self.files.len();
            for path in paths {
                if !self.files.contains(&path) {
                    let size = match std::fs::metadata(&path) {
                        Ok(metadata) => Some(metadata.len()),
                        Err(error) => {
                            self.log(
                                format!(
                                    "ファイルサイズを取得できません: {} ({error})",
                                    path.display()
                                ),
                                cx,
                            );
                            None
                        }
                    };
                    let dimensions = match image::image_dimensions(&path) {
                        Ok(dimensions) => Some(dimensions),
                        Err(error) => {
                            self.log(
                                format!("画像サイズを取得できません: {} ({error})", path.display()),
                                cx,
                            );
                            None
                        }
                    };
                    self.files.push(path);
                    self.file_sizes.push(size);
                    self.file_dimensions.push(dimensions);
                }
            }
            if self.files.len() != previous_file_count {
                let dimensions = self
                    .file_dimensions
                    .first()
                    .and_then(|dimensions| *dimensions);
                (self.output_width, self.output_height) = dimensions.unwrap_or((0, 0));
                self.active_dimension = None;
                self.dimension_input.clear();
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
        self.file_sizes.clear();
        self.file_dimensions.clear();
        self.output_width = 0;
        self.output_height = 0;
        self.active_dimension = None;
        self.dimension_input.clear();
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

    fn begin_dimension_edit(&mut self, field: GeometryField, cx: &mut Context<Self>) {
        self.active_dimension = Some(field);
        self.dimension_input = match field {
            GeometryField::OutputWidth => self.output_width.to_string(),
            GeometryField::OutputHeight => self.output_height.to_string(),
        };
        self.replace_dimension_on_input = true;
        cx.notify();
    }

    fn handle_dimension_key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) {
        let Some(field) = self.active_dimension else {
            return;
        };
        let key = event.keystroke.key.as_str();
        if key == "enter" {
            self.active_dimension = None;
            cx.notify();
            return;
        }
        if key == "backspace" {
            self.dimension_input.pop();
            self.replace_dimension_on_input = false;
        } else if let Some(character) = event.keystroke.key_char.as_deref()
            && character
                .chars()
                .all(|character| character.is_ascii_digit())
        {
            if self.replace_dimension_on_input {
                self.dimension_input.clear();
                self.replace_dimension_on_input = false;
            }
            self.dimension_input.push_str(character);
        } else {
            return;
        }

        if let Ok(value) = self.dimension_input.parse::<u32>() {
            match field {
                GeometryField::OutputWidth => self.output_width = value,
                GeometryField::OutputHeight => self.output_height = value,
            }
        } else if self.dimension_input.is_empty() {
            match field {
                GeometryField::OutputWidth => self.output_width = 0,
                GeometryField::OutputHeight => self.output_height = 0,
            }
        }
        cx.notify();
    }

    fn open_crop_view(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if cx.update_global(|windows: &mut AuxiliaryWindows, cx| {
            windows.activate_if_open(AuxiliaryWindowKind::Crop, cx)
        }) {
            return;
        }
        let Some(path) = self.files.first().cloned() else {
            self.log("トリミングする画像を先に選択してください。".to_string(), cx);
            cx.notify();
            return;
        };
        let image = match image::open(&path) {
            Ok(image) => image,
            Err(error) => {
                self.log(
                    format!("画像をプレビューできません: {} ({error})", path.display()),
                    cx,
                );
                cx.notify();
                return;
            }
        };
        let (source_width, source_height) = image.dimensions();
        let home = cx.entity();
        let crop = CropOptions {
            x: self.crop_x,
            y: self.crop_y,
            width: self.crop_width,
            height: self.crop_height,
        };
        let bounds = WindowBounds::centered(size(px(900.), px(700.)), cx);
        match cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                window_min_size: Some(size(px(900.), px(700.))),
                kind: WindowKind::Normal,
                is_resizable: false,
                ..WindowOptions::default()
            },
            move |_window, cx| {
                cx.new(|_| CropView::new(path, source_width, source_height, image, crop, home))
            },
        ) {
            Ok(handle) => {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
                cx.update_global(|windows: &mut AuxiliaryWindows, _| {
                    windows.register(AuxiliaryWindowKind::Crop, handle.into());
                });
                self.log("トリミング用の画像プレビューを開きました。".to_string(), cx);
            }
            Err(error) => {
                self.log(format!("トリミング画面を開けませんでした: {error}"), cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn apply_crop(&mut self, crop: CropOptions, cx: &mut Context<Self>) {
        self.crop_x = crop.x;
        self.crop_y = crop.y;
        self.crop_width = crop.width;
        self.crop_height = crop.height;
        self.output_width = crop.width;
        self.output_height = crop.height;
        self.log(
            format!(
                "トリミング範囲を設定しました: X {} px / Y {} px / {}×{} px",
                crop.x, crop.y, crop.width, crop.height
            ),
            cx,
        );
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
        if (self.crop_width == 0) != (self.crop_height == 0) {
            self.log("トリミング幅と高さは両方指定してください。".to_string(), cx);
            cx.notify();
            return;
        }

        let files = self.files.clone();
        let progress_weights = self
            .file_dimensions
            .iter()
            .zip(self.file_sizes.iter())
            .map(|(dimensions, size)| conversion_weight(*dimensions, *size))
            .collect::<Vec<_>>();
        let total_progress_weight = progress_weights.iter().copied().sum::<f64>().max(1.0);
        let output_dir = self.output_dir.clone();
        let template = self.name_template.clone();
        let options = Arc::new(ConversionOptions {
            format: self.format,
            jpeg_quality: self.jpeg_quality,
            png_compression: self.png_compression,
            gif_colors: self.gif_colors,
            ico_sizes: self.ico_sizes.clone(),
            crop: (self.crop_width > 0).then_some(CropOptions {
                x: self.crop_x,
                y: self.crop_y,
                width: self.crop_width,
                height: self.crop_height,
            }),
            resize: (self.output_width > 0 || self.output_height > 0).then_some(ResizeOptions {
                width: self.output_width,
                height: self.output_height,
            }),
        });

        self.completed = 0;
        self.current_progress = 0.0;
        self.is_converting = true;
        self.log(format!("{} 個の画像を変換します。", files.len()), cx);
        if let Some(crop) = options.crop {
            self.log(
                format!(
                    "変換設定: トリミング {}×{} px、開始位置 {}:{}",
                    crop.width, crop.height, crop.x, crop.y
                ),
                cx,
            );
        }
        if let Some(resize) = options.resize {
            self.log(
                format!(
                    "変換設定: リサイズ幅 {} px、リサイズ高さ {} px",
                    resize.width, resize.height
                ),
                cx,
            );
        }
        self.log(
            format!(
                "変換設定: 出力形式 {}、JPEG品質 {}、PNG圧縮レベル {}、GIF色数 {}",
                options.format.extension(),
                options.jpeg_quality,
                options.png_compression,
                options.gif_colors
            ),
            cx,
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let total = files.len();
            let mut completed_progress_weight = 0.0;
            let batch_size = thread::available_parallelism()
                .map(|parallelism| parallelism.get().clamp(2, 4))
                .unwrap_or(2);

            for batch in files.chunks(batch_size).enumerate() {
                let (batch_index, batch_files) = batch;
                let start_index = batch_index * batch_size;
                let batch_files = batch_files.to_vec();
                for (batch_offset, input) in batch_files.iter().enumerate() {
                    let index = start_index + batch_offset;
                    let file_number = index + 1;
                    let file_name = input
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("不明なファイル");
                    let _ = this.update(cx, |view, cx| {
                        view.log(format!("[{file_number}/{total}] 処理開始: {file_name}"), cx);
                        cx.notify();
                    });
                }
                let batch_output_dir = output_dir.clone();
                let batch_template = template.clone();
                let batch_options = Arc::clone(&options);
                let jobs = cx
                    .background_executor()
                    .spawn(async move {
                        batch_files
                            .par_iter()
                            .enumerate()
                            .map(|(batch_offset, input)| {
                                let index = start_index + batch_offset;
                                let destination = batch_output_dir
                                    .clone()
                                    .or_else(|| input.parent().map(PathBuf::from))
                                    .unwrap_or_else(|| PathBuf::from("."));
                                let output = available_output_path(&output_path(
                                    input,
                                    &destination,
                                    &batch_template,
                                    batch_options.format,
                                    index,
                                    total,
                                ));
                                let result = convert_file(input, &output, &batch_options);
                                (index + 1, output, result)
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;

                for (file_number, output, conversion) in jobs {
                    if let Some(weight) = progress_weights.get(file_number - 1) {
                        completed_progress_weight += *weight;
                    }
                    let _ = this.update(cx, |view, cx| {
                        view.completed += 1;
                        view.current_progress =
                            (completed_progress_weight / total_progress_weight) as f32;
                        view.current_progress = view.current_progress.clamp(0.0, 1.0);
                        match conversion {
                            Ok(()) => view.log(
                                format!("[{file_number}/{total}] 変換完了: {}", output.display()),
                                cx,
                            ),
                            Err(error) => view.log(
                                format!(
                                    "[{file_number}/{total}] 変換失敗: {} ({error})",
                                    output.display()
                                ),
                                cx,
                            ),
                        }
                        cx.notify();
                    });
                }
            }

            let _ = this.update(cx, |view, cx| {
                view.is_converting = false;
                view.current_progress = 1.0;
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
        self.begin_update_check(cx, false);
    }

    fn begin_update_check(&mut self, cx: &mut Context<Self>, startup: bool) {
        if self.is_checking_update {
            return;
        }
        self.is_checking_update = true;
        self.log(
            if startup {
                "起動時に更新を確認しています...".to_string()
            } else {
                "GitHubで更新を確認しています...".to_string()
            },
            cx,
        );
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
            if startup && release_to_open.is_none() {
                return;
            }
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

    fn dimension_input(
        &mut self,
        label: &'static str,
        field: GeometryField,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let value = match field {
            GeometryField::OutputWidth => self.output_width,
            GeometryField::OutputHeight => self.output_height,
        };
        let active = self.active_dimension == Some(field);
        let displayed = if active {
            self.dimension_input.clone()
        } else {
            value.to_string()
        };
        let field_for_click = field;
        div().flex_1().child(Self::form_row(
            label,
            div()
                .w(px(100.))
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(rgb(BG_SUBTLE))
                .border_1()
                .border_color(rgb(if active { BORDER_ACCENT } else { BORDER }))
                .text_xs()
                .text_color(rgb(TEXT_PRIMARY))
                .child(if active {
                    displayed
                } else {
                    format!("{displayed} px")
                })
                .track_focus(&self.dimension_focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, _, _, cx| {
                        view.begin_dimension_edit(field_for_click, cx)
                    }),
                )
                .on_key_down(
                    cx.listener(|view, event, _, cx| view.handle_dimension_key(event, cx)),
                ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{conversion_weight, format_file_size};

    #[test]
    fn formats_file_sizes_in_readable_units() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(1536), "1.5 KB");
        assert_eq!(format_file_size(2 * 1024 * 1024), "2.0 MB");
    }

    #[test]
    fn conversion_weight_prefers_pixel_count_and_falls_back_to_file_size() {
        assert_eq!(conversion_weight(Some((1920, 1080)), Some(512)), 1920.0 * 1080.0);
        assert_eq!(conversion_weight(None, Some(1536)), 1536.0);
        assert_eq!(conversion_weight(None, None), 1.0);
    }
}

impl Render for HomeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let progress = if self.files.is_empty() {
            0.0
        } else if self.is_converting {
            self.current_progress.clamp(0.0, 1.0)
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
                    let file_size = self
                        .file_sizes
                        .get(idx)
                        .and_then(|size| *size)
                        .map(format_file_size)
                        .unwrap_or_else(|| "取得不可".to_string());
                    let dimensions = self
                        .file_dimensions
                        .get(idx)
                        .and_then(|dimensions| *dimensions)
                        .map(|(width, height)| format!("{width}×{height} px"))
                        .unwrap_or_else(|| "寸法取得不可".to_string());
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
                                .child(format!("{filename}  ({file_size}, {dimensions})")),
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
        let source_dimensions = self
            .file_dimensions
            .first()
            .and_then(|dimensions| *dimensions)
            .map(|(width, height)| format!("{width} × {height} px"))
            .unwrap_or_else(|| "未選択".to_string());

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
                    // 5. トリミング
                    .child(Self::render_group(
                        "トリミング",
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(Self::form_row(
                                "画像上をドラッグして範囲指定",
                                Self::utility_button(
                                    "トリミング...",
                                    false,
                                    cx.listener(Self::open_crop_view),
                                ),
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_MUTED))
                                    .child("切り出し範囲の指定・変更はプレビュー画面で行います"),
                            ),
                    ))
                    // 6. 画像サイズ
                    .child(Self::render_group(
                        "画像サイズ",
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(Self::form_row(
                                "選択した元画像",
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child(source_dimensions),
                            ))
                            .child(Self::form_row(
                                "出力サイズ",
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child(format!(
                                        "{} px × {} px",
                                        self.output_width, self.output_height
                                    )),
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(self.dimension_input(
                                        "幅",
                                        GeometryField::OutputWidth,
                                        cx,
                                    ))
                                    .child(div().text_xs().text_color(rgb(TEXT_MUTED)).child("×"))
                                    .child(self.dimension_input(
                                        "高さ",
                                        GeometryField::OutputHeight,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_MUTED))
                                    .child("クリックして px 数値を入力。トリミング適用時は切り出しサイズを設定"),
                            ),
                    ))
                    // 7. ステータス / 進捗（Rufus風の緑プログレスバー）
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
            .into_any_element()
    }
}
