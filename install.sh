#!/bin/bash

# CapeIt 1.0 Installer Script
# Handles building, installing workspace binaries, systemd service, Polkit policy, icons, and desktop entry.

set -e

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
BLUE='\033[0;34m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

echo -e "${BLUE}========================================${NC}"
echo -e "${BLUE}      Starting CapeIt 1.0 Installer     ${NC}"
echo -e "${BLUE}========================================${NC}"

# 1. Check for Cargo / Rust
if ! command -v cargo &> /dev/null; then
    echo -e "${RED}Error: cargo not found. Please install Rust and Cargo (>= 1.75.0).${NC}"
    exit 1
fi

# 2. Check Optional Dependencies
echo -e "${BLUE}Checking optional hardware utilities...${NC}"
optdeps=("nvidia-smi" "inxi")
for dep in "${optdeps[@]}"; do
    if ! command -v "$dep" &> /dev/null; then
        echo -e "  - ${YELLOW}$dep: not detected (optional hardware features may be limited)${NC}"
    else
        echo -e "  - ${GREEN}$dep: detected${NC}"
    fi
done

# 3. Build workspace release binaries
echo -e "${BLUE}Building release binaries (capeitd, capeit, capeit-gui)...${NC}"
cargo build --release --workspace

# 4. Stop existing service if running
if command -v systemctl &> /dev/null && systemctl is-active --quiet capeitd; then
    echo -e "${BLUE}Stopping active capeitd service...${NC}"
    sudo systemctl stop capeitd
fi

# 5. Create capeit group if missing
echo -e "${BLUE}Configuring 'capeit' group...${NC}"
if ! getent group capeit > /dev/null 2>&1; then
    sudo groupadd -r capeit
    echo -e "${GREEN}Created 'capeit' system group.${NC}"
else
    echo -e "Group 'capeit' already exists."
fi

# Add current user to capeit group if running via sudo
TARGET_USER="${SUDO_USER:-$USER}"
if [ -n "$TARGET_USER" ] && [ "$TARGET_USER" != "root" ]; then
    echo -e "${BLUE}Adding user '${TARGET_USER}' to 'capeit' group...${NC}"
    sudo usermod -aG capeit "$TARGET_USER" || true
fi

# 6. Install Binaries to /usr/local/bin
echo -e "${BLUE}Installing binaries to /usr/local/bin/...${NC}"
sudo install -Dm755 target/release/capeitd /usr/local/bin/capeitd
sudo install -Dm755 target/release/capeit /usr/local/bin/capeit
sudo install -Dm755 target/release/capeit-gui /usr/local/bin/capeit-gui

# Also ensure /usr/bin symlink exists for systemd unit ExecStart
sudo ln -sf /usr/local/bin/capeitd /usr/bin/capeitd
sudo ln -sf /usr/local/bin/capeit /usr/bin/capeit
sudo ln -sf /usr/local/bin/capeit-gui /usr/bin/capeit-gui

# 7. Install Systemd Service, sysusers, and Polkit Policy
echo -e "${BLUE}Installing systemd service unit, sysusers, and Polkit policy...${NC}"
if [ -f "systemd/capeitd.service" ]; then
    sudo install -Dm644 systemd/capeitd.service /etc/systemd/system/capeitd.service
    if [ -d "/usr/lib/sysusers.d" ]; then
        sudo install -Dm644 systemd/sysusers.conf /usr/lib/sysusers.d/capeit.conf
    fi
    if [ -d "/usr/share/polkit-1/actions" ]; then
        sudo install -Dm644 systemd/org.capeit.hardware.policy /usr/share/polkit-1/actions/org.capeit.hardware.policy
    fi
    sudo systemctl daemon-reload
    sudo systemctl enable capeitd.service
    sudo systemctl restart capeitd.service
    echo -e "${GREEN}capeitd service enabled and started.${NC}"
else
    echo -e "${RED}Warning: systemd/capeitd.service not found.${NC}"
fi

# 8. Install Default Profiles Configuration
echo -e "${BLUE}Installing default configuration to /etc/capeit/profiles.toml...${NC}"
sudo mkdir -p /etc/capeit
if [ ! -f "/etc/capeit/profiles.toml" ] && [ -f "config/profiles.toml" ]; then
    sudo install -Dm644 config/profiles.toml /etc/capeit/profiles.toml
fi

# 9. Install Application Icon and Desktop Launcher
echo -e "${BLUE}Installing application icon and desktop launcher...${NC}"
ICON_DIR="/usr/share/icons/hicolor/scalable/apps"
sudo mkdir -p "$ICON_DIR"
if [ -f "assets/logo.svg" ]; then
    sudo install -Dm644 assets/logo.svg "$ICON_DIR/capeit.svg"
elif [ -f "crates/capeit-gui/src/logo.svg" ]; then
    sudo install -Dm644 crates/capeit-gui/src/logo.svg "$ICON_DIR/capeit.svg"
fi

if command -v gtk-update-icon-cache &> /dev/null; then
    sudo gtk-update-icon-cache /usr/share/icons/hicolor 2>/dev/null || true
fi

if [ -f "assets/capeit.desktop" ]; then
    sudo install -Dm644 assets/capeit.desktop /usr/share/applications/capeit.desktop
elif [ -f "capeit.desktop" ]; then
    sudo install -Dm644 capeit.desktop /usr/share/applications/capeit.desktop
fi

echo -e "${GREEN}========================================${NC}"
echo -e "${GREEN}      Installation Complete!           ${NC}"
echo -e "${GREEN}========================================${NC}"
echo -e "You can now run:"
echo -e "  - Headless CLI: ${BLUE}capeit status${NC}"
echo -e "  - Desktop GUI:  ${BLUE}capeit-gui${NC}"
