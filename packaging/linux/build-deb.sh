#!/bin/sh
# Baut update-agent_<version>_<arch>.deb aus target/release/update-agent (ohne Zusatzwerkzeuge).
# Aufruf aus dem Repo-Ordner: sh packaging/linux/build-deb.sh [Ausgabeordner]
set -eu
out="${1:-target/deb}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arch=$(dpkg --print-architecture)
root="$out/pkg"
rm -rf "$root"
install -d "$root/DEBIAN" "$root/usr/bin" "$root/usr/lib/systemd/system" "$root/usr/share/doc/update-agent"
install -m 0755 target/release/update-agent "$root/usr/bin/update-agent"
install -m 0644 packaging/linux/update-agent.service packaging/linux/update-agent.timer "$root/usr/lib/systemd/system/"
install -m 0644 README.md "$root/usr/share/doc/update-agent/README.md"
cat > "$root/DEBIAN/control" <<CONTROL
Package: update-agent
Version: $version
Architecture: $arch
Maintainer: Update-Agent <noreply@github.com>
Section: admin
Priority: optional
Depends: apt
Recommends: pkexec | policykit-1
Suggests: snapd, flatpak
Homepage: https://github.com/dytonpictures/update-agent
Description: Einfacher Update-Agent (apt, Snap, Flatpak)
 Zeigt verfügbare Updates aus apt, Snap und Flatpak an und installiert sie.
 Automatische Updates über einen systemd-Timer (standardmäßig aus):
 sudo systemctl enable --now update-agent.timer
CONTROL
dpkg-deb --root-owner-group --build "$root" "$out/update-agent_${version}_${arch}.deb"
