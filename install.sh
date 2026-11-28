#!/bin/bash

# CapeIt 1.0 Installer Script
# Default: Downloads and installs the latest prebuilt release binaries from GitHub Releases.
# Source build: Pass --from-source to compile locally with Cargo.

set -euo pipefail

REPO="rmia46/capeit"
ARCHIVE_NAME="capeit-linux-x86_64.tar.gz"
FROM_SOURCE=false
VERSION=""

RED='\033[0;31m'
GREEN='\033[0;32m'
BLUE='\033[0;34m'
YELLOW='\033[1;33m'
NC='\033[0m'

usage() {
    cat <<EOF
CapeIt 1.0 Installer

Usage:
  ./install.sh [OPTIONS]

Options:
  --version <tag>   Install a specific GitHub release tag (e.g. v1.0.0) instead of latest
  --from-source     Build release binaries locally using Cargo instead of downloading prebuilts
  -h, --help        Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --from-source)
            FROM_SOURCE=true
            shift
            ;;
        --version)
            if [[ $# -lt 2 ]]; then
                echo -e "${RED}Error: --version requires a release tag argument (e.g. v1.0.0).${NC}"
                exit 1
            fi
            VERSION="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo -e "${RED}Unknown option: $1${NC}"
            usage
            exit 1
            ;;
    esac
done

echo -e "${BLUE}========================================${NC}"
echo -e "${BLUE}      Starting CapeIt 1.0 Installer     ${NC}"
echo -e "${BLUE}========================================${NC}"

# Check optional runtime dependencies
echo -e "${BLUE}Checking optional hardware utilities...${NC}"
for dep in nvidia-smi inxi; do
    if command -v "$dep" &> /dev/null; then
        echo -e "  - ${GREEN}$dep: detected${NC}"
    else
        echo -e "  - ${YELLOW}$dep: not detected (optional hardware features may be limited)${NC}"
    fi
done

TMP_DIR=""
cleanup() {
    if [[ -n "$TMP_DIR" && -d "$TMP_DIR" ]]; then
        rm -rf "$TMP_DIR"
    fi
}
trap cleanup EXIT

BUNDLE_ROOT=""
BIN_DIR=""

if [[ "$FROM_SOURCE" == true ]]; then
    if ! command -v cargo &> /dev/null; then
        echo -e "${RED}Error: cargo not found. Install Rust (>= 1.75.0) or run without --from-source to use prebuilt binaries.${NC}"
        exit 1
    fi
    echo -e "${BLUE}Building release binaries from source (capeitd, capeit, capeit-gui)...${NC}"
    cargo build --release --workspace
    BUNDLE_ROOT="."
    BIN_DIR="target/release"
elif [[ -x "./bin/capeitd" && -x "./bin/capeit" && -x "./bin/capeit-gui" ]]; then
    echo -e "${BLUE}Using prebuilt binaries from local release bundle...${NC}"
    BUNDLE_ROOT="."
    BIN_DIR="./bin"
else
    ARCH="$(uname -m)"
    if [[ "$ARCH" != "x86_64" ]]; then
        echo -e "${RED}Error: Prebuilt binaries are currently published for x86_64 (detected: ${ARCH}).${NC}"
        echo -e "Please clone the repository and run: ${YELLOW}./install.sh --from-source${NC}"
        exit 1
    fi

    if [[ -n "$VERSION" ]]; then
        DOWNLOAD_URL="https://github.com/${REPO}/releases/download/${VERSION}/${ARCHIVE_NAME}"
        SHA_URL="https://github.com/${REPO}/releases/download/${VERSION}/${ARCHIVE_NAME}.sha256"
    else
        DOWNLOAD_URL="https://github.com/${REPO}/releases/latest/download/${ARCHIVE_NAME}"
        SHA_URL="https://github.com/${REPO}/releases/latest/download/${ARCHIVE_NAME}.sha256"
    fi

    TMP_DIR="$(mktemp -d)"
    ARCHIVE_PATH="${TMP_DIR}/${ARCHIVE_NAME}"
    SHA_PATH="${TMP_DIR}/${ARCHIVE_NAME}.sha256"

    echo -e "${BLUE}Downloading prebuilt release from GitHub...${NC}"
    echo -e "  URL: ${DOWNLOAD_URL}"
    if command -v curl &> /dev/null; then
        curl -fSL "$DOWNLOAD_URL" -o "$ARCHIVE_PATH"
        curl -fSL "$SHA_URL" -o "$SHA_PATH" 2>/dev/null || true
    elif command -v wget &> /dev/null; then
        wget -qO "$ARCHIVE_PATH" "$DOWNLOAD_URL"
        wget -qO "$SHA_PATH" "$SHA_URL" 2>/dev/null || true
    else
        echo -e "${RED}Error: Neither curl nor wget is installed.${NC}"
        exit 1
    fi

    if [[ -s "$SHA_PATH" ]] && command -v sha256sum &> /dev/null; then
        echo -e "${BLUE}Verifying SHA-256 checksum...${NC}"
        (cd "$TMP_DIR" && sha256sum -c "${ARCHIVE_NAME}.sha256")
    fi

    echo -e "${BLUE}Extracting release archive...${NC}"
    tar -xzf "$ARCHIVE_PATH" -C "$TMP_DIR"
    BUNDLE_ROOT="${TMP_DIR}/capeit-linux-x86_64"
    BIN_DIR="${BUNDLE_ROOT}/bin"
fi

# Stop existing service if running
if command -v systemctl &> /dev/null && systemctl is-active --quiet capeitd; then
    echo -e "${BLUE}Stopping active capeitd service...${NC}"
    sudo systemctl stop capeitd
fi

# Create capeit group if missing
echo -e "${BLUE}Configuring 'capeit' group...${NC}"
if ! getent group capeit > /dev/null 2>&1; then
    sudo groupadd -r capeit
    echo -e "${GREEN}Created 'capeit' system group.${NC}"
else
    echo -e "Group 'capeit' already exists."
fi

TARGET_USER="${SUDO_USER:-$USER}"
if [[ -n "$TARGET_USER" && "$TARGET_USER" != "root" ]]; then
    echo -e "${BLUE}Adding user '${TARGET_USER}' to 'capeit' group...${NC}"
    sudo usermod -aG capeit "$TARGET_USER" || true
fi

# Install binaries
echo -e "${BLUE}Installing binaries to /usr/local/bin/...${NC}"
sudo install -Dm755 "${BIN_DIR}/capeitd" /usr/local/bin/capeitd
sudo install -Dm755 "${BIN_DIR}/capeit" /usr/local/bin/capeit
sudo install -Dm755 "${BIN_DIR}/capeit-gui" /usr/local/bin/capeit-gui

# Ensure /usr/bin symlinks exist for systemd ExecStart
sudo ln -sf /usr/local/bin/capeitd /usr/bin/capeitd
sudo ln -sf /usr/local/bin/capeit /usr/bin/capeit
sudo ln -sf /usr/local/bin/capeit-gui /usr/bin/capeit-gui

# Install systemd service, sysusers, and Polkit policy
echo -e "${BLUE}Installing systemd service unit, sysusers, and Polkit policy...${NC}"
if [[ -f "${BUNDLE_ROOT}/systemd/capeitd.service" ]]; then
    sudo install -Dm644 "${BUNDLE_ROOT}/systemd/capeitd.service" /etc/systemd/system/capeitd.service
    if [[ -d "/usr/lib/sysusers.d" && -f "${BUNDLE_ROOT}/systemd/sysusers.conf" ]]; then
        sudo install -Dm644 "${BUNDLE_ROOT}/systemd/sysusers.conf" /usr/lib/sysusers.d/capeit.conf
    fi
    if [[ -d "/usr/share/polkit-1/actions" && -f "${BUNDLE_ROOT}/systemd/org.capeit.hardware.policy" ]]; then
        sudo install -Dm644 "${BUNDLE_ROOT}/systemd/org.capeit.hardware.policy" /usr/share/polkit-1/actions/org.capeit.hardware.policy
    fi
    sudo systemctl daemon-reload
    sudo systemctl enable capeitd.service
    sudo systemctl restart capeitd.service
    echo -e "${GREEN}capeitd service enabled and started.${NC}"
else
    echo -e "${YELLOW}Warning: systemd/capeitd.service not found in bundle.${NC}"
fi

# Install default profiles configuration (preserve existing user config)
echo -e "${BLUE}Checking /etc/capeit/profiles.toml...${NC}"
sudo mkdir -p /etc/capeit
if [[ ! -f "/etc/capeit/profiles.toml" && -f "${BUNDLE_ROOT}/config/profiles.toml" ]]; then
    sudo install -Dm644 "${BUNDLE_ROOT}/config/profiles.toml" /etc/capeit/profiles.toml
    echo -e "${GREEN}Installed default profiles to /etc/capeit/profiles.toml.${NC}"
fi

# Install application icon and desktop launcher
echo -e "${BLUE}Installing application icon and desktop launcher...${NC}"
ICON_DIR="/usr/share/icons/hicolor/scalable/apps"
sudo mkdir -p "$ICON_DIR"
if [[ -f "${BUNDLE_ROOT}/assets/logo.svg" ]]; then
    sudo install -Dm644 "${BUNDLE_ROOT}/assets/logo.svg" "${ICON_DIR}/capeit.svg"
elif [[ -f "crates/capeit-gui/src/logo.svg" ]]; then
    sudo install -Dm644 "crates/capeit-gui/src/logo.svg" "${ICON_DIR}/capeit.svg"
fi

if command -v gtk-update-icon-cache &> /dev/null; then
    sudo gtk-update-icon-cache /usr/share/icons/hicolor 2>/dev/null || true
fi

if [[ -f "${BUNDLE_ROOT}/assets/capeit.desktop" ]]; then
    sudo install -Dm644 "${BUNDLE_ROOT}/assets/capeit.desktop" /usr/share/applications/capeit.desktop
elif [[ -f "capeit.desktop" ]]; then
    sudo install -Dm644 "capeit.desktop" /usr/share/applications/capeit.desktop
fi

echo -e "${GREEN}========================================${NC}"
echo -e "${GREEN}      Installation Complete!           ${NC}"
echo -e "${GREEN}========================================${NC}"
echo -e "If you were newly added to the 'capeit' group, log out and back in for permissions to apply."
echo -e "You can now run:"
echo -e "  - Headless CLI: ${BLUE}capeit status${NC}"
echo -e "  - Desktop GUI:  ${BLUE}capeit-gui${NC}"
