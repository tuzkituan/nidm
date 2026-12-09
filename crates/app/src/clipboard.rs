//! Offers to download links copied to the clipboard.

pub struct Watcher {
    clipboard: Option<arboard::Clipboard>,
    last: String,
}

impl Watcher {
    pub fn new() -> Self {
        let mut clipboard = arboard::Clipboard::new().ok();
        // What was copied before the app started is not an offer.
        let last = clipboard.as_mut().and_then(|c| c.get_text().ok()).unwrap_or_default();
        Self { clipboard, last }
    }

    /// A newly copied download link, if any.
    pub fn poll(&mut self) -> Option<String> {
        let text = self.clipboard.as_mut()?.get_text().ok()?;
        if text == self.last {
            return None;
        }
        self.last = text;
        let url = self.last.trim();
        looks_like_download(url).then(|| url.to_owned())
    }
}

const EXTENSIONS: &[&str] = &[
    "7z", "aac", "apk", "appimage", "avi", "bin", "bz2", "dmg", "deb", "epub", "exe", "flac", "flatpak", "gz", "img",
    "iso", "jar", "m4a", "mkv", "mov", "mp3", "mp4", "msi", "ogg", "pdf", "pkg", "rar", "rpm", "tar", "tgz", "wav",
    "webm", "xz", "zip", "zst",
];

fn looks_like_download(s: &str) -> bool {
    if !(s.starts_with("http://") || s.starts_with("https://")) || s.contains(char::is_whitespace) {
        return false;
    }
    let path = s.split(['?', '#']).next().unwrap_or("");
    let last = path.rsplit('/').next().unwrap_or("");
    last.rsplit_once('.')
        .is_some_and(|(_, ext)| EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::looks_like_download;

    #[test]
    fn detects_file_links() {
        assert!(looks_like_download("https://mirror.example.org/fedora/Fedora-43.iso"));
        assert!(looks_like_download("http://x.org/a/B.ZIP?token=1"));
        assert!(!looks_like_download("https://example.org/article.html"));
        assert!(!looks_like_download("https://example.org/"));
        assert!(!looks_like_download("see https://x.org/a.zip"));
        assert!(!looks_like_download("ftp://x.org/a.zip"));
    }
}
