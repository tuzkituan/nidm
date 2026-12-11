# Packs the prebuilt tree from scripts/package.sh; nothing is compiled here.
Name:           nidm
Version:        %{_version}
Release:        1%{?dist}
Summary:        Download manager with segmented, resumable downloads
License:        MIT
URL:            https://github.com/tuzkituan/nidm
Requires:       gtk4 >= 4.12
Requires:       libadwaita >= 1.6

%global debug_package %{nil}
%global __strip /bin/true

%description
nidm downloads files over several connections at once, pauses and resumes
them even after a restart, and takes downloads from the browser through its
extension. It has a GTK 4 and libadwaita interface.

%install
cp -a %{_stage}/. %{buildroot}/

%files
%license /usr/share/licenses/nidm/LICENSE
/usr/bin/nidm
/usr/bin/nidm-host
/usr/share/applications/io.github.tuzkituan.nidm.desktop
/usr/share/icons/hicolor/256x256/apps/io.github.tuzkituan.nidm.png
/usr/share/icons/hicolor/scalable/apps/io.github.tuzkituan.nidm.svg
/usr/lib/mozilla/native-messaging-hosts/com.tuzkituan.nidm.json
/usr/lib64/mozilla/native-messaging-hosts/com.tuzkituan.nidm.json
%config(noreplace) /etc/opt/chrome/native-messaging-hosts/com.tuzkituan.nidm.json
%config(noreplace) /etc/chromium/native-messaging-hosts/com.tuzkituan.nidm.json
%config(noreplace) /etc/opt/edge/native-messaging-hosts/com.tuzkituan.nidm.json
%config(noreplace) /etc/opt/brave.com/brave/native-messaging-hosts/com.tuzkituan.nidm.json

%changelog
* Fri Dec 11 2026 Tuan Nguyen <tuannguyenitpy@gmail.com> - 0.1.4-1
- Finished downloads whose file was deleted now say so

* Fri Dec 11 2026 Tuan Nguyen <tuannguyenitpy@gmail.com> - 0.1.3-1
- Long links no longer break the details window

* Thu Dec 10 2026 Tuan Nguyen <tuannguyenitpy@gmail.com> - 0.1.2-1
- Start on login option

* Wed Dec 09 2026 Tuan Nguyen <tuannguyenitpy@gmail.com> - 0.1.1-1
- New icons, name shown as NIDM

* Wed Dec 09 2026 Tuan Nguyen <tuannguyenitpy@gmail.com> - 0.1.0-1
- First release
