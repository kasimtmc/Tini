//! The frosted glass of the tab pill, the mini player, the menus and the dialogs: what is behind the node is
//! blurred (within its shape), a translucent tint of the surface over it, the node's own content sharp.

use kompoz::named_args;
use kompoz::prelude::*;
use kompoz::ui::draw::{BlurType, BlurredEdgeTreatment};

/// The tag of a menu's or a dialog's glass (and of nothing else), for tests.
pub const GLASS_TAG: &str = "glass";

/// How opaque the tint of a menu or a dialog is (the pill's is 0.55, the mini player's 0.72): text is read on it.
pub const OVERLAY_TINT: f32 = 0.72;

/// `modifier` drawn as frosted glass of `shape`: the blur of what is behind it, then the surface's tint at `alpha`
/// over that, clipped to the shape.
pub fn glass(modifier: Modifier, shape: impl Shape + Clone + 'static, alpha: f32) -> Modifier {
    let tint = named_args!(
        MaterialTheme::color_scheme()
            .surface_container_highest
            .copy(alpha = alpha)
    );
    named_args!(modifier.blur(
        24.dp(),
        edge_treatment = BlurredEdgeTreatment(shape.clone()),
        blur_type = BlurType::Morph
    ))
    .clip(shape)
    .background(tint)
}

/// The glass of a menu or a dialog: [`glass`] at [`OVERLAY_TINT`], tagged [`GLASS_TAG`].
pub fn overlay_glass(modifier: Modifier, shape: impl Shape + Clone + 'static) -> Modifier {
    glass(modifier.test_tag(GLASS_TAG), shape, OVERLAY_TINT)
}

/// The corners of a menu and of a dialog.
pub fn menu_shape() -> RoundedCornerShape {
    RoundedCornerShape(16.dp())
}

/// The corners of a dialog.
pub fn dialog_shape() -> RoundedCornerShape {
    RoundedCornerShape(28.dp())
}
