//! The tabs of a wide window (600 dp and more): a navigation rail at the side, each tab an icon over its name.

use crate::ui::shell::{TABS, Tab, set_tab, tab_name};
use kompoz::prelude::*;
use std::rc::Rc;

/// The rail, `now` picked.
#[kompozable]
pub fn Rail(now: Tab) {
    NavigationRail(
        modifier = Modifier.test_tag("rail"),
        container_color = Color::Transparent,
        content = move || {
            Spacer(modifier = Modifier.height(56.dp()));
            for each in TABS {
                let on = now == each;
                NavigationRailItem(
                    selected = on,
                    on_click = move || set_tab(each),
                    icon = move || VectorIcon(each.icon(on), None),
                    label = Some(Rc::new(move || Text(tab_name(each))) as Rc<dyn Fn()>),
                );
            }
        },
    );
}
