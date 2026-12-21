#!/bin/sh
# Baut update-agent_<version>_<arch>.deb aus target/release/update-agent (ohne Zusatzwerkzeuge).
# Aufruf aus dem Repo-Ordner: sh packaging/linux/build-deb.sh [Ausgabeordner]
set -eu
out="${1:-target/deb}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arch=$(dpkg --print-architecture)
root="$out/pkg"
rm -rf "$root"
install -d "$root/DEBIAN" "$root/usr/bin" "$root/usr/lib/systemd/system" "$root/usr/share/doc/update-agent" \
    "$root/usr/share/applications" "$root/etc/xdg/autostart"
install -m 0755 target/release/update-agent "$root/usr/bin/update-agent"
install -m 0644 packaging/linux/update-agent.service packaging/linux/update-agent.timer "$root/usr/lib/systemd/system/"
install -m 0644 README.md "$root/usr/share/doc/update-agent/README.md"
# Startmenü-Eintrag und Autostart des Symbols im Infobereich (abschaltbar pro Benutzer)
install -m 0644 packaging/linux/update-agent.desktop "$root/usr/share/applications/update-agent.desktop"
install -m 0644 packaging/linux/update-agent-tray.desktop "$root/etc/xdg/autostart/update-agent.desktop"
# Programmsymbol in mehreren Größen – gezeichnet vom Programm selbst (wie unter Windows)
for size in 32 48 64 128 256; do
    dir="$root/usr/share/icons/hicolor/${size}x${size}/apps"
    install -d "$dir"
    target/release/update-agent write-icon "$dir/update-agent.png" "$size"
    chmod 0644 "$dir/update-agent.png"
done
cat > "$root/DEBIAN/control" <<CONTROL
Package: update-agent
Version: $version
Architecture: $arch
Maintainer: Update-Agent <noreply@github.com>
Section: admin
Priority: optional
Depends: apt, curl, libgtk-3-0t64 | libgtk-3-0, libxdo3, libayatana-appindicator3-1, libxkbcommon-x11-0, libegl1
Recommends: pkexec | policykit-1, libnotify-bin, xdg-utils, fonts-dejavu-core
Suggests: snapd, flatpak
Homepage: https://github.com/dytonpictures/update-agent
Description: Einfacher Update-Agent (apt, Snap, Flatpak)
 Zeigt verfügbare Updates aus apt, Snap und Flatpak in einem Fenster an und
 installiert sie. Ein Symbol im Infobereich sucht alle 6 Stunden im Hintergrund.
 Automatische Updates über einen systemd-Timer (standardmäßig aus, im Fenster
 unter „Automatisch installieren“ einschaltbar).
CONTROL
# Konfigurationsdatei unter /etc: Änderungen des Admins bleiben bei Updates erhalten
echo "/etc/xdg/autostart/update-agent.desktop" > "$root/DEBIAN/conffiles"
dpkg-deb --root-owner-group --build "$root" "$out/update-agent_${version}_${arch}.deb"
