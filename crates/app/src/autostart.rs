//! Start on login: an XDG autostart entry on Linux, a LaunchAgent on macOS
//! and a Run key on Windows. Each starts nidm with `--hidden`, in the tray.

use std::io;
#[cfg(not(windows))]
use std::path::PathBuf;

pub const HIDDEN: &str = "--hidden";

fn exe() -> io::Result<String> {
    Ok(std::env::current_exe()?.display().to_string())
}

#[cfg(target_os = "linux")]
fn entry() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("autostart/io.github.tuzkituan.nidm.desktop"))
}

#[cfg(target_os = "linux")]
fn contents() -> io::Result<String> {
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=NIDM\nComment=Download manager\n\
         Exec=\"{}\" {HIDDEN}\nIcon=io.github.tuzkituan.nidm\nTerminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        exe()?
    ))
}

#[cfg(target_os = "macos")]
fn entry() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/LaunchAgents/io.github.tuzkituan.nidm.plist"))
}

#[cfg(target_os = "macos")]
fn contents() -> io::Result<String> {
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>io.github.tuzkituan.nidm</string>
  <key>ProgramArguments</key><array><string>{}</string><string>{HIDDEN}</string></array>
  <key>RunAtLoad</key><true/>
</dict>
</plist>
"#,
        exe()?
    ))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn enabled() -> bool {
    entry().is_some_and(|p| p.exists())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn set(on: bool) -> io::Result<()> {
    let path = entry().ok_or_else(|| io::Error::other("no home directory"))?;
    if on {
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, contents()?)
    } else {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
}

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn reg(args: &[&str]) -> io::Result<bool> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let status = std::process::Command::new("reg")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    Ok(status.success())
}

#[cfg(windows)]
pub fn enabled() -> bool {
    reg(&["query", RUN_KEY, "/v", "NIDM"]).unwrap_or(false)
}

#[cfg(windows)]
pub fn set(on: bool) -> io::Result<()> {
    if on {
        let cmd = format!("\"{}\" {HIDDEN}", exe()?);
        if !reg(&["add", RUN_KEY, "/v", "NIDM", "/t", "REG_SZ", "/d", &cmd, "/f"])? {
            return Err(io::Error::other("reg add failed"));
        }
    } else if enabled() && !reg(&["delete", RUN_KEY, "/v", "NIDM", "/f"])? {
        return Err(io::Error::other("reg delete failed"));
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn entry_runs_hidden() {
        let text = super::contents().unwrap();
        assert!(text.contains(&format!("\" {}\n", super::HIDDEN)));
    }
}
