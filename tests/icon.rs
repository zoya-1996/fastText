//! The app icon's files: `resources/AppIcon.ico`, which `build.rs` puts
//! into the Windows exe, and the resource file that names it. Whether the
//! exe really carries it can only be seen where it is built: the Windows
//! job of `.github/workflows/package.yml` looks.

use std::path::Path;

fn resource(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("resources").join(name)).unwrap()
}

fn u16_at(data: &[u8], at: usize) -> usize {
    u16::from_le_bytes([data[at], data[at + 1]]) as usize
}

fn u32_at(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}

#[test]
fn the_windows_icon_has_every_size_windows_asks_for() {
    let icon = resource("AppIcon.ico");
    // A directory first: nothing, 1 for an icon, how many pictures.
    assert_eq!((u16_at(&icon, 0), u16_at(&icon, 2)), (0, 1));
    let mut sizes = Vec::new();
    for entry in 0..u16_at(&icon, 4) {
        let at = 6 + 16 * entry;
        // A byte each for width and height, 0 standing for 256.
        let side = if icon[at] == 0 { 256 } else { icon[at] as usize };
        assert_eq!(icon[at + 1], icon[at]);
        assert_eq!((u16_at(&icon, at + 4), u16_at(&icon, at + 6)), (1, 32));
        let (length, offset) = (u32_at(&icon, at + 8), u32_at(&icon, at + 12));
        let picture = &icon[offset..offset + length];
        if side == 256 {
            assert!(picture.starts_with(b"\x89PNG\r\n\x1a\n"));
        } else {
            // A bitmap: its header, the colors, then a mask of one bit a
            // pixel with its rows rounded up to four bytes; the height in
            // the header counts both.
            assert_eq!(u32_at(picture, 0), 40);
            assert_eq!((u32_at(picture, 4), u32_at(picture, 8)), (side, side * 2));
            assert_eq!((u16_at(picture, 12), u16_at(picture, 14)), (1, 32));
            assert_eq!(length, 40 + side * side * 4 + (side + 31) / 32 * 4 * side);
            // Something is drawn: the middle is the plate, the corner is
            // outside its rounded edge. Rows go from the bottom up.
            let alpha = |x: usize, y: usize| picture[40 + (y * side + x) * 4 + 3];
            assert_eq!((alpha(side / 2, side / 2), alpha(0, 0)), (255, 0));
        }
        sizes.push(side);
    }
    assert_eq!(sizes, [16, 20, 24, 32, 40, 48, 64, 256]);
}

#[test]
fn the_exe_is_given_the_icon_as_icon_1() {
    // Explorer shows it, and GPUI loads icon 1 for the window's title bar
    // and the taskbar; under any other number there would be none.
    let script = String::from_utf8(resource("fastText.rc")).unwrap();
    assert!(script.lines().any(|line| line.trim() == r#"1 ICON "AppIcon.ico""#));
}
