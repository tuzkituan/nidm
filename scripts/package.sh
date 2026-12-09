#!/usr/bin/env bash
# Builds the Linux release into dist/: .deb, .rpm (Fedora), .pkg.tar.zst (Arch),
# a tarball and the browser extension zips. The .rpm and Arch packages are
# made in Fedora and Arch containers with rootless podman, whose root is the
# calling user, so files written to /src stay owned by them.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app_id=io.github.tuzkituan.nidm
host=com.tuzkituan.nidm
chrome_id=fhaabjkklhflmfelpmmajbibkpmlcnej
dist=$root/dist
stage=$dist/stage

rm -rf "$dist"
mkdir -p "$dist"

cargo build --release -p nidm -p nidm-host
(cd extension && bun install --frozen-lockfile && bun run zip)

# The installed file tree, shared by every package.
install -Dm755 target/release/nidm "$stage/usr/bin/nidm"
install -Dm755 target/release/nidm-host "$stage/usr/bin/nidm-host"
install -Dm644 "packaging/$app_id.desktop" "$stage/usr/share/applications/$app_id.desktop"
install -Dm644 assets/nidm.png "$stage/usr/share/icons/hicolor/256x256/apps/$app_id.png"
install -Dm644 "assets/$app_id.svg" "$stage/usr/share/icons/hicolor/scalable/apps/$app_id.svg"
install -Dm644 LICENSE "$stage/usr/share/licenses/nidm/LICENSE"
manifest() {
  printf '{\n  "name": "%s",\n  "description": "NIDM download manager",\n  "path": "/usr/bin/nidm-host",\n  "type": "stdio",\n  %s\n}\n' "$host" "$1"
}
for dir in etc/opt/chrome etc/chromium etc/opt/edge etc/opt/brave.com/brave; do
  manifest "\"allowed_origins\": [\"chrome-extension://$chrome_id/\"]" |
    install -Dm644 /dev/stdin "$stage/$dir/native-messaging-hosts/$host.json"
done
for dir in usr/lib/mozilla usr/lib64/mozilla; do
  manifest '"allowed_extensions": ["nidm@tuzkituan"]' |
    install -Dm644 /dev/stdin "$stage/$dir/native-messaging-hosts/$host.json"
done

# Debian and Ubuntu.
deb=$dist/deb
cp -a "$stage" "$deb"
rm -rf "$deb/usr/lib64" "$deb/usr/share/licenses"
install -Dm644 LICENSE "$deb/usr/share/doc/nidm/copyright"
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<CONTROL
Package: nidm
Version: $version
Architecture: amd64
Maintainer: Tuan Nguyen <tuannguyenitpy@gmail.com>
Depends: libgtk-4-1 (>= 4.12), libadwaita-1-0 (>= 1.6), libc6 (>= 2.39), libgcc-s1
Section: net
Priority: optional
Homepage: https://github.com/tuzkituan/nidm
Description: Download manager with segmented, resumable downloads
 nidm downloads files over several connections at once, pauses and resumes
 them even after a restart, and takes downloads from the browser through its
 extension. It has a GTK 4 and libadwaita interface.
CONTROL
(cd "$deb" && find etc -type f | sed 's|^|/|') > "$deb/DEBIAN/conffiles"
dpkg-deb --root-owner-group -Zxz --build "$deb" "$dist/nidm_${version}_amd64.deb"

# Fedora.
podman run --rm -v "$root:/src:Z" registry.fedoraproject.org/fedora:latest bash -euc "
  dnf -y -q install rpm-build >/dev/null
  rpmbuild -bb /src/packaging/nidm.spec --define '_version $version' --define '_stage /src/dist/stage' \
    --define '_rpmdir /src/dist/rpm' --define 'dist %{nil}' --quiet"
mv "$dist"/rpm/x86_64/*.rpm "$dist/"

# Arch. makepkg will not run as root.
podman run --rm -v "$root:/src:Z" docker.io/library/archlinux:latest bash -euc "
  pacman -Sy --noconfirm --needed fakeroot >/dev/null
  useradd -m builder
  cp -a /src/dist/stage /home/builder/stage && cp /src/packaging/PKGBUILD /home/builder/
  chown -R builder /home/builder
  su builder -c 'cd ~ && NIDM_VERSION=$version NIDM_STAGE=/home/builder/stage PKGEXT=.pkg.tar.zst makepkg --nodeps --noconfirm >/dev/null'
  cp /home/builder/nidm-$version-1-x86_64.pkg.tar.zst /src/dist/"

# Tarball, installed with its own install.sh into ~/.local.
tar_dir=nidm-$version-linux-x86_64
mkdir -p "$dist/$tar_dir/bin" "$dist/$tar_dir/assets" "$dist/$tar_dir/scripts"
cp target/release/nidm target/release/nidm-host "$dist/$tar_dir/bin/"
cp assets/nidm.png "assets/$app_id.svg" "$dist/$tar_dir/assets/"
cp scripts/install.sh "$dist/$tar_dir/scripts/"
cp LICENSE README.md "$dist/$tar_dir/"
tar -C "$dist" -czf "$dist/$tar_dir.tar.gz" "$tar_dir"

cp "extension/.output/nidm-extension-$version-chrome.zip" "$dist/nidm-extension-$version-chrome.zip"
cp "extension/.output/nidm-extension-$version-firefox.zip" "$dist/nidm-extension-$version-firefox.zip"

rm -rf "$stage" "$deb" "$dist/rpm" "$dist/$tar_dir"
(cd "$dist" && sha256sum -- * > SHA256SUMS)
ls -l "$dist"
