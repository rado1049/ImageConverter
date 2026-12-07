#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod features;
mod libs;

use app::navigator::Navigator;
use app::window_manager::AuxiliaryWindows;
use features::log::log_view::AppLogs;
use gpui::{
    App, AppContext, Application, AssetSource, SharedString, WindowBounds, WindowOptions, px, size,
};
use std::borrow::Cow;

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let bytes = match path {
            "icon/update.png" => include_bytes!("../assets/icon/update.png").as_slice(),
            "icon/Information.png" => include_bytes!("../assets/icon/information.png").as_slice(),
            "icon/document.png" => include_bytes!("../assets/icon/document.png").as_slice(),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(bytes)))
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

fn main() {
    Application::new()
        .with_assets(AppAssets)
        .run(|cx: &mut App| {
            cx.set_global(AppLogs::new());
            cx.set_global(AuxiliaryWindows::new());
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::centered(size(px(410.), px(670.)), cx)),
                    window_min_size: Some(size(px(360.), px(480.))),
                    ..WindowOptions::default()
                },
                |_window, cx| cx.new(Navigator::new),
            )
            .unwrap();
        });
}
