//! Checks on the files the release is made from.

use sha2::{Digest, Sha256};

/// The Store icons are drawn from the app icon by `mise run icons`, which notes the icon's checksum.
#[test]
fn store_icons_are_drawn_from_the_current_icon() {
    let icon = std::fs::read("assets/icon/plandeck-icon.png").unwrap();
    let hex: String = Sha256::digest(&icon).iter().map(|b| format!("{b:02x}")).collect();
    let stamp = std::fs::read_to_string("packaging/windows/Assets/source.sha256").unwrap();
    assert_eq!(stamp.trim(), hex, "assets/icon/plandeck-icon.png changed: run `mise run icons` and commit packaging/windows/Assets");
}
