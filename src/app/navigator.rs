use crate::app::window_manager::AuxiliaryWindows;
use crate::features::home::HomeView;
use gpui::{AnyView, Context, Window, div, prelude::*};

pub struct Navigator {
    home: AnyView,
    _close_auxiliary_windows_on_release: gpui::Subscription,
}

impl Navigator {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let close_auxiliary_windows_on_release = cx.on_release(|_, cx| {
            cx.update_global(|windows: &mut AuxiliaryWindows, cx| windows.close_all(cx));
        });
        Self {
            home: cx.new(HomeView::new).into(),
            _close_auxiliary_windows_on_release: close_auxiliary_windows_on_release,
        }
    }
}

impl Render for Navigator {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&format!("ImageConverter {}", env!("CARGO_PKG_VERSION")));
        div().size_full().child(self.home.clone())
    }
}
