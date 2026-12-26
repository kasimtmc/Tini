//! The tabs of a wide window (600 dp and more): a navigation rail at the side, each tab an icon over its name.

use crate::ui::shell::{TABS, Tab, set_tab, tab_name};
use kompoz::prelude::*;
use std::rc::Rc;

/// The rail, `now` picked (Devices dimmed: a tap only says it is coming).
#[kompozable]
pub fn Rail(now: Tab) {
    NavigationRail(
        modifier = Modifier.test_tag("rail"),
        container_color = Color::Transparent,
        content = move || {
            Spacer(modifier = Modifier.height(56.dp()));
            for each in TABS {
                let on = now == each;
                let dim = if each.enabled() { 1.0 } else { 0.38 };
                NavigationRailItem(
                    selected = on,
                    on_click = move || set_tab(each),
                    icon = move || VectorIcon(each.icon(on), None, modifier = Modifier.alpha(dim)),
                    label = Some(Rc::new(move || Text(tab_name(each), modifier = Modifier.alpha(dim))) as Rc<dyn Fn()>),
                );
            }
        },
    );
}
