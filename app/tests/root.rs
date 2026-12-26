//! Tını's first screen: the app composed headless shows its name. Its own process: one UI thread.

#[test]
fn the_app_shows_its_name() {
    let rule = kompoz::test::KompozTestRule::new(tini::App);
    rule.wait_for_idle();
    rule.on_node_with_text("Tını").assert_exists();
}
