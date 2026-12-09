#!/usr/bin/env bash
# Installs nidm for the current user (Linux), building it first when run
# from the repo:
# binaries, launcher entry, icon and the browser native messaging host.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
bin=${PREFIX:-$HOME/.local}/bin
share=${XDG_DATA_HOME:-$HOME/.local/share}
host=com.tuzkituan.nidm
app_id=io.github.tuzkituan.nidm
chrome_id=fhaabjkklhflmfelpmmajbibkpmlcnej
firefox_id=nidm@tuzkituan

# From a release tarball the binaries are prebuilt; from the repo, build them.
if [ -x "$root/bin/nidm" ]; then
  built=$root/bin
else
  cargo build --release --manifest-path "$root/Cargo.toml" -p nidm -p nidm-host
  built=$root/target/release
fi
install -Dm755 "$built/nidm" "$bin/nidm"
install -Dm755 "$built/nidm-host" "$bin/nidm-host"
install -Dm644 "$root/assets/nidm.png" "$share/icons/hicolor/256x256/apps/$app_id.png"
install -Dm644 "$root/assets/$app_id.svg" "$share/icons/hicolor/scalable/apps/$app_id.svg"

install -Dm644 /dev/stdin "$share/applications/$app_id.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=NIDM
Comment=Download manager
Exec=$bin/nidm %U
Icon=$app_id
Terminal=false
Categories=Network;FileTransfer;
StartupWMClass=$app_id
DESKTOP

manifest() {
  cat <<JSON
{
  "name": "$host",
  "description": "NIDM download manager",
  "path": "$bin/nidm-host",
  "type": "stdio",
  $1
}
JSON
}

chromium_dirs=(
  "$HOME/.config/google-chrome"
  "$HOME/.config/chromium"
  "$HOME/.config/BraveSoftware/Brave-Browser"
  "$HOME/.config/microsoft-edge"
  "$HOME/.config/vivaldi"
)
for dir in "${chromium_dirs[@]}"; do
  [ -d "$dir" ] || continue
  manifest "\"allowed_origins\": [\"chrome-extension://$chrome_id/\"]" |
    install -Dm644 /dev/stdin "$dir/NativeMessagingHosts/$host.json"
  echo "native host: $dir"
done

for dir in "$HOME/.mozilla" "$HOME/snap/firefox/common/.mozilla"; do
  [ -d "$dir" ] || continue
  manifest "\"allowed_extensions\": [\"$firefox_id\"]" |
    install -Dm644 /dev/stdin "$dir/native-messaging-hosts/$host.json"
  echo "native host: $dir"
done

echo "installed nidm to $bin"
