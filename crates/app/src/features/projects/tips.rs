//! The panel's tooltips. A test sees which were built.

use gpui_kit::*;

use crate::shared::ui;

/// A tooltip saying `text`.
pub(super) fn tip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |window, cx| {
        #[cfg(test)]
        BUILT.with(|built| built.borrow_mut().push(text.to_string()));
        ui::tooltip(text.clone()).build(window, cx)
    }
}

#[cfg(test)]
thread_local! {
    static BUILT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The tooltips built since last asked.
#[cfg(all(test, unix))]
pub(crate) fn tips_built_take() -> Vec<String> {
    BUILT.with(|built| std::mem::take(&mut *built.borrow_mut()))
}
