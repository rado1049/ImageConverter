use gpui::{AnyWindowHandle, App};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AuxiliaryWindowKind {
    Crop,
    Info,
    Log,
    Update,
}

struct AuxiliaryWindow {
    kind: AuxiliaryWindowKind,
    handle: AnyWindowHandle,
}

#[derive(Default)]
pub struct AuxiliaryWindows {
    handles: Vec<AuxiliaryWindow>,
}

impl AuxiliaryWindows {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, kind: AuxiliaryWindowKind, handle: AnyWindowHandle) {
        self.handles.push(AuxiliaryWindow { kind, handle });
    }

    pub fn activate_if_open(&mut self, kind: AuxiliaryWindowKind, cx: &mut App) -> bool {
        let mut activated = false;
        self.handles.retain(|entry| {
            entry
                .handle
                .update(cx, |_, window, _| {
                    if entry.kind == kind && !activated {
                        window.activate_window();
                        activated = true;
                    }
                })
                .is_ok()
        });
        activated
    }

    pub fn close_all(&mut self, cx: &mut App) {
        for entry in self.handles.drain(..) {
            let _ = entry
                .handle
                .update(cx, |_, window, _| window.remove_window());
        }
    }
}

impl gpui::Global for AuxiliaryWindows {}
