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
