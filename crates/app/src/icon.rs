//! Icons rendered from the SVGs in assets/ by scripts/icons.py.

pub struct Image {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// White glyph for the tray, like the other top bar icons.
pub fn tray() -> Image {
    decode(include_bytes!("../../../assets/tray.png"))
}

/// The app icon. GTK takes it from the icon theme instead.
#[cfg(not(target_os = "linux"))]
pub fn app() -> Image {
    decode(include_bytes!("../../../assets/nidm.png"))
}

fn decode(bytes: &[u8]) -> Image {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().expect("bundled PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("bundled PNG size")];
    let info = reader.next_frame(&mut rgba).expect("bundled PNG");
    rgba.truncate(info.buffer_size());
    Image {
        rgba,
        width: info.width,
        height: info.height,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tray_icon_decodes_to_rgba() {
        let img = super::tray();
        assert_eq!((img.width, img.height), (64, 64));
        assert_eq!(img.rgba.len(), 64 * 64 * 4);
    }
}
