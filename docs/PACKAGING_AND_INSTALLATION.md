# CapeIt 1.0 — Packaging, Installation & Distribution

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Overview & System Integration

CapeIt 1.0 is distributed as three synchronized binaries:
1. `capeitd`: The privileged root background service (`/usr/bin/capeitd`).
2. `capeit`: The headless CLI tool (`/usr/bin/capeit`).
3. `capeit-gui`: The Slint desktop client (`/usr/bin/capeit-gui`).

The suite integrates with systemd, Polkit, XDG desktop specifications, and standard distribution packaging standards (Arch Linux AUR, Fedora RPM, Debian DEB).

---

## 2. Linux Distribution Packaging Specifications

### 2.1 Arch Linux / Manjaro / CachyOS (`PKGBUILD`)
```bash
# Maintainer: CapeIt Packaging Team <maintainers@capeit.org>
pkgname=capeit
pkgver=1.0.0
pkgrel=1
pkgdesc="Modular, laptop-first Linux performance management suite (Rust + Slint)"
arch=('x86_64')
url="https://github.com/rmia46/capeit"
license=('MIT')
depends=('gcc-libs' 'hicolor-icon-theme')
optdepends=(
    'nvidia-utils: NVIDIA GPU locked clocks & power capping'
    'inxi: Detailed hardware specification reporting'
    'polkit: Graphical authorization for unprivileged users'
)
makedepends=('cargo' 'git')
source=("$pkgname-$pkgver.tar.gz")
sha256sums=('SKIP')

build() {
    cd "$pkgname-$pkgver"
    cargo build --release --locked --all-targets
}

check() {
    cd "$pkgname-$pkgver"
    cargo test --release --locked
}

package() {
    cd "$pkgname-$pkgver"
    # Binaries
    install -Dm755 target/release/capeitd "$pkgdir/usr/bin/capeitd"
    install -Dm755 target/release/capeit "$pkgdir/usr/bin/capeit"
    install -Dm755 target/release/capeit-gui "$pkgdir/usr/bin/capeit-gui"

    # Systemd & Security
    install -Dm644 systemd/capeitd.service "$pkgdir/usr/lib/systemd/system/capeitd.service"
    install -Dm644 systemd/sysusers.conf "$pkgdir/usr/lib/sysusers.d/capeit.conf"
    install -Dm644 systemd/org.capeit.hardware.policy "$pkgdir/usr/share/polkit-1/actions/org.capeit.hardware.policy"

    # Default Profiles
    install -Dm644 config/profiles.toml "$pkgdir/etc/capeit/profiles.toml"

    # Desktop & Icon
    install -Dm644 assets/capeit.desktop "$pkgdir/usr/share/applications/capeit.desktop"
    install -Dm644 assets/logo.svg "$pkgdir/usr/share/icons/hicolor/scalable/apps/capeit.svg"
}
```

### 2.2 Fedora / RHEL 9+ (`capeit.spec`)
```spec
Name:           capeit
Version:        1.0.0
Release:        1%{?dist}
Summary:        Laptop-first Linux hardware and thermal management suite
License:        MIT
URL:            https://github.com/rmia46/capeit
Source0:        %{name}-%{version}.tar.gz

BuildRequires:  cargo
BuildRequires:  rust >= 1.75.0
BuildRequires:  systemd-rpm-macros

Requires:       systemd
Recommends:     inxi

%description
CapeIt is a modular Linux hardware and thermal management suite providing
native in-kernel CPU, GPU, platform thermal profile, and battery health controls.

%prep
%autosetup

%build
cargo build --release --locked

%install
install -Dpm 0755 target/release/capeitd %{buildroot}%{_bindir}/capeitd
install -Dpm 0755 target/release/capeit %{buildroot}%{_bindir}/capeit
install -Dpm 0755 target/release/capeit-gui %{buildroot}%{_bindir}/capeit-gui

install -Dpm 0644 systemd/capeitd.service %{buildroot}%{_unitdir}/capeitd.service
install -Dpm 0644 systemd/sysusers.conf %{buildroot}%{_sysusersdir}/capeit.conf
install -Dpm 0644 systemd/org.capeit.hardware.policy %{buildroot}%{_datadir}/polkit-1/actions/org.capeit.hardware.policy
install -Dpm 0644 config/profiles.toml %{buildroot}%{_sysconfdir}/capeit/profiles.toml
install -Dpm 0644 assets/capeit.desktop %{buildroot}%{_datadir}/applications/capeit.desktop
install -Dpm 0644 assets/logo.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/capeit.svg

%post
%systemd_post capeitd.service

%preun
%systemd_preun capeitd.service

%postun
%systemd_postun_with_restart capeitd.service
```

---

## 3. Post-Installation & Group Management

1. **User Group Addition:**
   To allow an unprivileged user to execute CLI commands without entering sudo passwords:
   ```bash
   sudo usermod -aG capeit $USER
   ```
2. **Enabling the Service:**
   ```bash
   sudo systemctl daemon-reload
   sudo systemctl enable --now capeitd.service
   ```
3. **Validating Installation:**
   ```bash
   capeit status
   capeit doctor
   ```
