//! A tooltip over an icon-only button: its name, the same words as the icon's description (a long press, the mouse
//! over it, or the keyboard's focus shows it).

use kompoz::prelude::*;

/// `content` with a plain tooltip of `text` above it (none when `text` is empty).
#[kompozable]
pub fn Tip(text: String, content: impl Fn() + 'static) {
    if text.is_empty() {
        content();
        return;
    }
    TooltipBox(
        position_provider = TooltipDefaults.remember_tooltip_position_provider(TooltipAnchorPosition::Above),
        tooltip = move |s: &dyn TooltipScope| {
            let text = text.clone();
            s.PlainTooltip(content = move || Text(text.clone()))
        },
        state = remember_tooltip_state(),
        content = content,
    );
}
