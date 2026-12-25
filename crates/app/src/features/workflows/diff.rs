//! Diff lines as the Workflows screen shows them: wrapped, colored by sign.
use crate::shared::ui;
use gentle_core::workflows::literal;
use gpui_kit::component::v_flex;
use gpui_kit::*;

pub(super) fn mono() -> Div {
    div()
        .min_w_0()
        .font_family(ui::mono())
        .text_size(ui::code_rems(12.))
}

pub(super) fn diff_rows<'a>(rows: impl IntoIterator<Item = &'a str>) -> Div {
    let mut code = v_flex().min_w_0().p_2().rounded_md().bg(ui::surface());
    for row in rows {
        let color = match row.as_bytes().first() {
            Some(b'+') => ui::success(),
            Some(b'-') => ui::danger(),
            _ => ui::muted(),
        };
        code = code.child(mono().text_color(color).child(literal(row)));
    }
    code
}
