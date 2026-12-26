//! What the bridge makes of words about the shield. Nothing here turns it on: that would be written
//! into the settings of whoever runs the tests. `tests/shield.rs` does it with settings of its own.

use super::*;

#[test]
fn it_is_off_and_a_card_that_says_so_again_is_over() {
    let dir = world(&[("theseus", "mock:none.json")]);
    let mut helm = helm(dir.path(), None, Mode::Yolo);
    assert!(matches!(Said::parse("/shield"), Said::Shield(None)));
    assert!(matches!(
        Said::parse("/shield on"),
        Said::Shield(Some(true))
    ));
    assert!(matches!(Said::parse("/shield up"), Said::Unknown(_)));
    assert_eq!(helm.moot("/shield off").unwrap().en(), "it is so already");
    assert_eq!(helm.moot("/shield on"), None);
    assert!(!helm.shield(), "yolo turns nothing on");
    let said = helm.submit("/shield").unwrap();
    let said = said.en();
    assert!(said.starts_with("The shield is off"), "{said}");
    assert!(said.contains("/shield on"), "{said}");
}
