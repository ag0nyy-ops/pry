// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Puts the icons in pry.exe: the app's as resource 1, then one per file
//! kind for "Open with" (the numbers are used in src/system.rs).

const FILE_ICONS: &[&str] = &["text", "video", "audio", "image", "html", "docs", "archive", "3d", "unknown"];

fn main() {
    println!("cargo:rerun-if-changed=../assets/icons");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id("../assets/icons/pry.ico", "1");
    for (i, kind) in FILE_ICONS.iter().enumerate() {
        res.set_icon_with_id(&format!("../assets/icons/pry-{kind}.ico"), &(i + 2).to_string());
    }
    res.compile().expect("couldn't build the Windows resources");
}
