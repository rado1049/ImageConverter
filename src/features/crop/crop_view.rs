use crate::features::home::{CropOptions, HomeView};
use gpui::{
    Context, Entity, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Size, Window, div,
    img, prelude::*, px, rgb, rgba, size,
};
use std::path::PathBuf;
use std::sync::Arc;

const PREVIEW_MARGIN_X: f32 = 30.0;
const PREVIEW_MARGIN_Y: f32 = 24.0;
const MAX_PREVIEW_WIDTH: u32 = 840;
const MAX_PREVIEW_HEIGHT: u32 = 480;
const MIN_CONTENT_WIDTH: f32 = 520.0;
const MIN_WINDOW_HEIGHT: f32 = 360.0;
const HEADER_HEIGHT: f32 = 76.0;
const FOOTER_HEIGHT: f32 = 68.0;
const HANDLE_SIZE: f32 = 8.0;

pub(crate) struct CropView {
    path: PathBuf,
    preview: Arc<gpui::RenderImage>,
    source_width: u32,
    source_height: u32,
    preview_width: u32,
    preview_height: u32,
    scale: f32,
    drag_start: (f32, f32),
    drag_end: (f32, f32),
    dragging: bool,
    last_window_size: Option<Size<gpui::Pixels>>,
    home: Entity<HomeView>,
}

impl CropView {
    pub(crate) fn new(
        path: PathBuf,
        source_width: u32,
        source_height: u32,
        image: image::DynamicImage,
        initial_crop: CropOptions,
        home: Entity<HomeView>,
    ) -> Self {
        let scale = (MAX_PREVIEW_WIDTH as f32 / source_width as f32)
            .min(MAX_PREVIEW_HEIGHT as f32 / source_height as f32)
            .min(1.0);
        let preview_width = ((source_width as f32 * scale).round() as u32).max(1);
        let preview_height = ((source_height as f32 * scale).round() as u32).max(1);
        let mut preview_image = image
            .resize_exact(
                preview_width,
                preview_height,
                image::imageops::FilterType::Lanczos3,
            )
            .into_rgba8();
        for pixel in preview_image.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let (start, end) = if initial_crop.width == 0 || initial_crop.height == 0 {
            ((0.0, 0.0), (preview_width as f32, preview_height as f32))
        } else {
            let start = (
                (initial_crop.x as f32 * scale).clamp(0.0, preview_width as f32),
                (initial_crop.y as f32 * scale).clamp(0.0, preview_height as f32),
            );
            let end = (
                ((initial_crop.x.saturating_add(initial_crop.width)) as f32 * scale)
                    .clamp(start.0, preview_width as f32),
                ((initial_crop.y.saturating_add(initial_crop.height)) as f32 * scale)
                    .clamp(start.1, preview_height as f32),
            );
            (start, end)
        };

        Self {
            path,
            preview: Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
                preview_image,
            )])),
            source_width,
            source_height,
            preview_width,
            preview_height,
            scale,
            drag_start: start,
            drag_end: end,
            dragging: false,
            last_window_size: None,
            home,
        }
    }

    fn content_width(&self) -> f32 {
        (self.preview_width as f32 + PREVIEW_MARGIN_X * 2.0).max(MIN_CONTENT_WIDTH)
    }

    fn total_height(&self) -> f32 {
        (HEADER_HEIGHT + self.preview_height as f32 + PREVIEW_MARGIN_Y * 2.0 + FOOTER_HEIGHT)
            .max(MIN_WINDOW_HEIGHT)
    }

    fn preview_left(&self, window: &Window) -> f32 {
        let window_width = f32::from(window.bounds().size.width);
        (window_width - self.preview_width as f32) * 0.5
    }

    fn preview_top(&self, window: &Window) -> f32 {
        let body_top = HEADER_HEIGHT;
        let window_height = f32::from(window.bounds().size.height);
        let body_height = (window_height - HEADER_HEIGHT - FOOTER_HEIGHT).max(0.0);
        body_top + (body_height - self.preview_height as f32) * 0.5
    }

    fn preview_position(&self, event_x: f32, event_y: f32, window: &Window) -> (f32, f32) {
        (
            (event_x - self.preview_left(window)).clamp(0.0, self.preview_width as f32),
            (event_y - self.preview_top(window)).clamp(0.0, self.preview_height as f32),
        )
    }

    fn start_selection(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) {
        let point = self.preview_position(
            f32::from(event.position.x),
            f32::from(event.position.y),
            window,
        );
        self.drag_start = point;
        self.drag_end = point;
        self.dragging = true;
        cx.notify();
    }

    fn update_selection(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.dragging {
            self.drag_end = self.preview_position(
                f32::from(event.position.x),
                f32::from(event.position.y),
                window,
            );
            cx.notify();
        }
    }

    fn finish_selection(&mut self, event: &MouseUpEvent, window: &Window, cx: &mut Context<Self>) {
        if self.dragging {
            self.drag_end = self.preview_position(
                f32::from(event.position.x),
                f32::from(event.position.y),
                window,
            );
            self.dragging = false;
            cx.notify();
        }
    }

    fn select_full_image(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.drag_start = (0.0, 0.0);
        self.drag_end = (self.preview_width as f32, self.preview_height as f32);
        self.dragging = false;
        cx.notify();
    }

    fn crop_options(&self) -> CropOptions {
        let left = self.drag_start.0.min(self.drag_end.0);
        let top = self.drag_start.1.min(self.drag_end.1);
        let right = self.drag_start.0.max(self.drag_end.0);
        let bottom = self.drag_start.1.max(self.drag_end.1);
        let x = (left / self.scale)
            .floor()
            .clamp(0.0, self.source_width as f32) as u32;
        let y = (top / self.scale)
            .floor()
            .clamp(0.0, self.source_height as f32) as u32;
        let right = (right / self.scale)
            .ceil()
            .clamp(x as f32, self.source_width as f32) as u32;
        let bottom = (bottom / self.scale)
            .ceil()
            .clamp(y as f32, self.source_height as f32) as u32;
        CropOptions {
            x,
            y,
            width: right.saturating_sub(x),
            height: bottom.saturating_sub(y),
        }
    }

    fn apply_crop(&mut self, _: &gpui::MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let crop = self.crop_options();
        if crop.width == 0 || crop.height == 0 {
            return;
        }
        let _ = self.home.update(cx, |home, cx| home.apply_crop(crop, cx));
        window.remove_window();
    }

    fn cancel(&mut self, _: &gpui::MouseUpEvent, window: &mut Window, _: &mut Context<Self>) {
        window.remove_window();
    }
}

impl Render for CropView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title("ImageConverter - トリミング");

        let total_width = self.content_width();
        let total_height = self.total_height();
        let target_size: Size<gpui::Pixels> = size(px(total_width), px(total_height));
        if self.last_window_size != Some(target_size) {
            self.last_window_size = Some(target_size);
            window.defer(cx, move |window, _| {
                window.resize(target_size);
            });
        }

        let preview_left = self.preview_left(window);
        let preview_top = self.preview_top(window);
        let left = self.drag_start.0.min(self.drag_end.0);
        let top = self.drag_start.1.min(self.drag_end.1);
        let right = self.drag_start.0.max(self.drag_end.0);
        let bottom = self.drag_start.1.max(self.drag_end.1);
        let width = (self.drag_start.0 - self.drag_end.0).abs();
        let height = (self.drag_start.1 - self.drag_end.1).abs();
        let crop = self.crop_options();
        let can_apply = crop.width > 0 && crop.height > 0;
        let side_mask_height = (bottom - top).max(0.0);
        let bottom_mask_height = (self.preview_height as f32 - bottom).max(0.0);
        let half_handle = HANDLE_SIZE * 0.5;

        let file_name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("画像")
            .to_string();

        div()
            .relative()
            .flex()
            .flex_col()
            .justify_between()
            .size_full()
            .bg(rgb(0xe9edf2))
            .text_color(rgb(0x1a1a1a))
            .child(
                // ヘッダー領域
                div()
                    .w_full()
                    .h(px(HEADER_HEIGHT))
                    .px_5()
                    .py_3()
                    .bg(rgb(0xffffff))
                    .border_b_1()
                    .border_color(rgb(0xc8d0d9))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0x1a1a1a))
                                    .child(file_name),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(rgb(0xe9edf2))
                                    .border_1()
                                    .border_color(rgb(0xc8d0d9))
                                    .text_xs()
                                    .text_color(rgb(0x46515e))
                                    .child(format!(
                                        "元サイズ {} × {} px",
                                        self.source_width, self.source_height
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .text_xs()
                            .text_color(rgb(0x5c5c5c))
                            .child("画像をドラッグしてトリミング範囲を選択してください")
                            .child("複数選択時は先頭画像の範囲を全体に適用"),
                    ),
            )
            .child(
                // プレビューキャンバス領域（上下左右中央配置）
                div()
                    .absolute()
                    .left(px(preview_left))
                    .top(px(preview_top))
                    .w(px(self.preview_width as f32))
                    .h(px(self.preview_height as f32))
                    .rounded_md()
                    .overflow_hidden()
                    .bg(rgb(0x202830))
                    .border_1()
                    .border_color(rgb(0x8995a3))
                    .shadow_sm()
                    .cursor_crosshair()
                    .child(img(self.preview.clone()).size_full())
                    // 上部マスク
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .w(px(self.preview_width as f32))
                            .h(px(top))
                            .bg(rgba(0x101820aa)),
                    )
                    // 下部マスク
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(bottom))
                            .w(px(self.preview_width as f32))
                            .h(px(bottom_mask_height))
                            .bg(rgba(0x101820aa)),
                    )
                    // 左側マスク
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(top))
                            .w(px(left))
                            .h(px(side_mask_height))
                            .bg(rgba(0x101820aa)),
                    )
                    // 右側マスク
                    .child(
                        div()
                            .absolute()
                            .left(px(right))
                            .top(px(top))
                            .w(px((self.preview_width as f32 - right).max(0.0)))
                            .h(px(side_mask_height))
                            .bg(rgba(0x101820aa)),
                    )
                    // 選択枠
                    .child(
                        div()
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .w(px(width))
                            .h(px(height))
                            .bg(rgba(0x00aaff18))
                            .border_2()
                            .border_color(rgb(0x39c5ff)),
                    )
                    // 四隅のハンドルマーカー
                    .when(width > 2.0 && height > 2.0, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left(px(left - half_handle))
                                .top(px(top - half_handle))
                                .w(px(HANDLE_SIZE))
                                .h(px(HANDLE_SIZE))
                                .rounded_xs()
                                .bg(rgb(0xffffff))
                                .border_1()
                                .border_color(rgb(0x39c5ff)),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(right - half_handle))
                                .top(px(top - half_handle))
                                .w(px(HANDLE_SIZE))
                                .h(px(HANDLE_SIZE))
                                .rounded_xs()
                                .bg(rgb(0xffffff))
                                .border_1()
                                .border_color(rgb(0x39c5ff)),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(left - half_handle))
                                .top(px(bottom - half_handle))
                                .w(px(HANDLE_SIZE))
                                .h(px(HANDLE_SIZE))
                                .rounded_xs()
                                .bg(rgb(0xffffff))
                                .border_1()
                                .border_color(rgb(0x39c5ff)),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(right - half_handle))
                                .top(px(bottom - half_handle))
                                .w(px(HANDLE_SIZE))
                                .h(px(HANDLE_SIZE))
                                .rounded_xs()
                                .bg(rgb(0xffffff))
                                .border_1()
                                .border_color(rgb(0x39c5ff)),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, event, window, cx| {
                            view.start_selection(event, window, cx)
                        }),
                    )
                    .on_mouse_move(cx.listener(|view, event, window, cx| {
                        view.update_selection(event, window, cx)
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|view, event, window, cx| {
                            view.finish_selection(event, window, cx)
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|view, event, window, cx| {
                            view.finish_selection(event, window, cx)
                        }),
                    ),
            )
            .child(
                // フッター領域
                div()
                    .w_full()
                    .h(px(FOOTER_HEIGHT))
                    .px_5()
                    .py_3()
                    .bg(rgb(0xffffff))
                    .border_t_1()
                    .border_color(rgb(0xc8d0d9))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0x5c5c5c))
                                            .child("選択サイズ"),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(0x1a1a1a))
                                            .child(format!("{} × {} px", crop.width, crop.height)),
                                    ),
                            )
                            .child(div().w(px(1.0)).h(px(28.0)).bg(rgb(0xc8d0d9)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div().text_xs().text_color(rgb(0x5c5c5c)).child("開始位置"),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(0x46515e))
                                            .child(format!("X: {} px, Y: {} px", crop.x, crop.y)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .px_3()
                                    .py_1p5()
                                    .rounded_sm()
                                    .bg(rgb(0xffffff))
                                    .hover(|s| s.bg(rgb(0xe9edf2)))
                                    .border_1()
                                    .border_color(rgb(0xc8c8c8))
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(rgb(0x1a1a1a))
                                    .child("全体を選択")
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(Self::select_full_image),
                                    ),
                            )
                            .child(
                                div()
                                    .px_3()
                                    .py_1p5()
                                    .rounded_sm()
                                    .bg(rgb(0xffffff))
                                    .hover(|s| s.bg(rgb(0xe9edf2)))
                                    .border_1()
                                    .border_color(rgb(0xc8c8c8))
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(rgb(0x46515e))
                                    .child("キャンセル")
                                    .on_mouse_up(MouseButton::Left, cx.listener(Self::cancel)),
                            )
                            .child(
                                div()
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded_sm()
                                    .bg(rgb(0x0078d4))
                                    .when(can_apply, |el| {
                                        el.hover(|s| s.bg(rgba(0x0078d4e6))).cursor_pointer()
                                    })
                                    .when(!can_apply, |el| el.opacity(0.45))
                                    .text_color(rgb(0xffffff))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_sm()
                                    .child("この範囲を適用")
                                    .on_mouse_up(MouseButton::Left, cx.listener(Self::apply_crop)),
                            ),
                    ),
            )
    }
}
