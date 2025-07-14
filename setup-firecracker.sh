#!/bin/bash

# Firecracker Setup Script
# This script downloads and sets up Firecracker with necessary components

set -e

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

# Configuration
FIRECRACKER_DIR="/opt/firecracker"
KERNEL_VERSION="5.10.186"

# Get latest Firecracker version dynamically
get_latest_version() {
    log "Fetching latest Firecracker version..."
    release_url="https://github.com/firecracker-microvm/firecracker/releases"
    latest=$(basename $(curl -fsSLI -o /dev/null -w %{url_effective} ${release_url}/latest))
    
    if [[ -z "$latest" ]]; then
        error "Failed to fetch latest version. Please check your internet connection."
    fi
    
    log "Latest Firecracker version: $latest"
    echo "$latest"
}

log() {
    echo -e "${GREEN}[INFO]${NC} $1"
}

warn() {
    echo -e "${YELLOW}[WARN]${NC} $1"
}

error() {
    echo -e "${RED}[ERROR]${NC} $1"
    exit 1
}

check_root() {
    if [[ $EUID -ne 0 ]]; then
        error "This script must be run as root (use sudo)"
    fi
}

check_arch() {
    ARCH=$(uname -m)
    if [[ "$ARCH" != "x86_64" ]]; then
        error "Firecracker only supports x86_64 architecture, found: $ARCH"
    fi
    log "Architecture check passed: $ARCH"
}

check_kvm() {
    if [[ ! -e /dev/kvm ]]; then
        error "/dev/kvm not found. Make sure KVM is enabled in BIOS and kvm kernel module is loaded"
    fi
    
    if [[ ! -w /dev/kvm ]]; then
        error "/dev/kvm is not writable. Make sure your user is in the 'kvm' group"
    fi
    
    log "KVM check passed"
}

create_directories() {
    log "Creating directories..."
    mkdir -p "$FIRECRACKER_DIR"/{bin,kernels,rootfs,images}
    mkdir -p /var/log/firecracker
}

download_firecracker() {
    # Get the latest version dynamically
    FIRECRACKER_VERSION=$(get_latest_version)
    
    log "Downloading Firecracker $FIRECRACKER_VERSION..."
    
    cd "$FIRECRACKER_DIR/bin"
    
    # Download firecracker binary
    curl -L -o firecracker.tgz \
        "https://github.com/firecracker-microvm/firecracker/releases/download/${FIRECRACKER_VERSION}/firecracker-${FIRECRACKER_VERSION}-x86_64.tgz"
    
    if [[ ! -f firecracker.tgz ]]; then
        error "Failed to download Firecracker archive"
    fi
    
    # Extract
    tar -xzf firecracker.tgz
    
    # Move binaries to the right place
    mv release-${FIRECRACKER_VERSION}-x86_64/firecracker-${FIRECRACKER_VERSION}-x86_64 firecracker
    mv release-${FIRECRACKER_VERSION}-x86_64/jailer-${FIRECRACKER_VERSION}-x86_64 jailer
    
    # Cleanup
    rm -rf release-${FIRECRACKER_VERSION}-x86_64 firecracker.tgz
    
    # Make executable
    chmod +x firecracker jailer
    
    # Verify installation
    if ./firecracker --version; then
        log "Firecracker binaries downloaded and verified successfully"
    else
        error "Firecracker installation verification failed"
    fi
}

download_kernel() {
    log "Downloading Linux kernel for Firecracker..."
    
    cd "$FIRECRACKER_DIR/kernels"
    
    # Try to get the latest kernel from Firecracker releases
    FIRECRACKER_VERSION=$(get_latest_version)
    
    # Download prebuilt kernel - try official release first, fallback to quickstart
    kernel_url="https://github.com/firecracker-microvm/firecracker/releases/download/${FIRECRACKER_VERSION}/vmlinux.bin"
    fallback_url="https://s3.amazonaws.com/spec.ccfc.min/img/quickstart_guide/x86_64/kernels/vmlinux.bin"
    
    if curl -fsSL -o vmlinux.bin "$kernel_url"; then
        log "Downloaded kernel from official release"
    elif curl -fsSL -o vmlinux.bin "$fallback_url"; then
        log "Downloaded kernel from quickstart guide (fallback)"
    else
        error "Failed to download kernel from both sources"
    fi
    
    # Verify the kernel file
    if [[ ! -f vmlinux.bin ]] || [[ ! -s vmlinux.bin ]]; then
        error "Kernel download failed or file is empty"
    fi
    
    # Create a symlink for easier access
    ln -sf "$FIRECRACKER_DIR/kernels/vmlinux.bin" "$FIRECRACKER_DIR/vmlinux"
    
    log "Kernel downloaded successfully ($(du -h vmlinux.bin | cut -f1))"
}

create_basic_rootfs() {
    log "Creating basic Ubuntu rootfs..."
    
    cd "$FIRECRACKER_DIR/rootfs"
    
    # Download a basic Ubuntu rootfs
    rootfs_url="https://s3.amazonaws.com/spec.ccfc.min/img/quickstart_guide/x86_64/rootfs/bionic.rootfs.ext4"
    
    if curl -fsSL -o ubuntu-20.04.ext4 "$rootfs_url"; then
        log "Downloaded Ubuntu 20.04 rootfs"
    else
        error "Failed to download rootfs"
    fi
    
    # Verify the rootfs file
    if [[ ! -f ubuntu-20.04.ext4 ]] || [[ ! -s ubuntu-20.04.ext4 ]]; then
        error "Rootfs download failed or file is empty"
    fi
    
    # Create a copy for Docker-enabled image
    cp ubuntu-20.04.ext4 ubuntu-docker.ext4
    
    log "Basic rootfs created successfully ($(du -h ubuntu-20.04.ext4 | cut -f1))"
}

setup_networking() {
    log "Setting up networking..."
    
    # Install bridge utilities if not present
    if ! command -v brctl &> /dev/null; then
        if command -v apt-get &> /dev/null; then
            apt-get update && apt-get install -y bridge-utils
        elif command -v yum &> /dev/null; then
            yum install -y bridge-utils
        else
            warn "Please install bridge-utils manually"
        fi
    fi
    
    # Create a bridge for Firecracker VMs
    if ! ip link show fcbr0 &> /dev/null; then
        ip link add name fcbr0 type bridge
        ip addr add 172.16.0.1/24 dev fcbr0
        ip link set fcbr0 up
        log "Created bridge fcbr0 with IP 172.16.0.1/24"
    else
        log "Bridge fcbr0 already exists"
    fi
    
    # Enable IP forwarding
    echo 1 > /proc/sys/net/ipv4/ip_forward
    echo 'net.ipv4.ip_forward = 1' >> /etc/sysctl.conf
    
    # Setup iptables rules for NAT
    iptables -t nat -A POSTROUTING -o $(ip route | grep default | awk '{print $5}' | head -1) -j MASQUERADE
    iptables -A FORWARD -i fcbr0 -o $(ip route | grep default | awk '{print $5}' | head -1) -j ACCEPT
    iptables -A FORWARD -i $(ip route | grep default | awk '{print $5}' | head -1) -o fcbr0 -m state --state RELATED,ESTABLISHED -j ACCEPT
    
    log "Networking setup completed"
}

create_systemd_service() {
    log "Creating systemd service..."
    
    cat > /etc/systemd/system/firecracker-manager.service << EOF
[Unit]
Description=Firecracker Container Manager
After=network.target

[Service]
Type=simple
User=root
WorkingDirectory=$FIRECRACKER_DIR
ExecStart=$FIRECRACKER_DIR/bin/firecracker-manager
Restart=always
RestartSec=10

[Install]
WantedBy=multi-user.target
EOF

    systemctl daemon-reload
    log "Systemd service created"
}

create_helper_scripts() {
    log "Creating helper scripts..."
    
    # Create tap interface helper
    cat > "$FIRECRACKER_DIR/bin/create-tap.sh" << 'EOF'
#!/bin/bash
TAP_NAME=$1
if [[ -z "$TAP_NAME" ]]; then
    echo "Usage: $0 <tap-name>"
    exit 1
fi

ip tuntap add $TAP_NAME mode tap
ip link set $TAP_NAME master fcbr0
ip link set $TAP_NAME up
EOF

    # Create cleanup script
    cat > "$FIRECRACKER_DIR/bin/cleanup.sh" << 'EOF'
#!/bin/bash
echo "Cleaning up Firecracker resources..."

# Kill all firecracker processes
pkill -f firecracker

# Remove tap interfaces
for tap in $(ip link show | grep tap | cut -d: -f2 | cut -d@ -f1); do
    ip link delete $tap 2>/dev/null
done

# Remove socket files
rm -f /tmp/firecracker-*.socket

echo "Cleanup completed"
EOF

    chmod +x "$FIRECRACKER_DIR/bin/create-tap.sh"
    chmod +x "$FIRECRACKER_DIR/bin/cleanup.sh"
    
    log "Helper scripts created"
}

setup_permissions() {
    log "Setting up permissions..."
    
    # Add firecracker group
    groupadd -f firecracker
    
    # Set ownership
    chown -R root:firecracker "$FIRECRACKER_DIR"
    chmod -R 755 "$FIRECRACKER_DIR"
    
    # Make binaries executable
    chmod +x "$FIRECRACKER_DIR/bin"/*
    
    log "Permissions set up"
}

create_config_file() {
    log "Creating configuration file..."
    
    cat > "$FIRECRACKER_DIR/config.json" << EOF
{
    "firecracker_binary": "$FIRECRACKER_DIR/bin/firecracker",
    "kernel_path": "$FIRECRACKER_DIR/vmlinux",
    "rootfs_base_path": "$FIRECRACKER_DIR/rootfs",
    "socket_path": "/tmp",
    "bridge_name": "fcbr0",
    "bridge_ip": "172.16.0.1/24",
    "vm_ip_range": "172.16.0.0/24"
}
EOF

    log "Configuration file created"
}

add_to_path() {
    log "Adding Firecracker to PATH..."
    
    # Add to system PATH
    echo "export PATH=\$PATH:$FIRECRACKER_DIR/bin" > /etc/profile.d/firecracker.sh
    
    # Create symlinks in /usr/local/bin
    ln -sf "$FIRECRACKER_DIR/bin/firecracker" /usr/local/bin/firecracker
    ln -sf "$FIRECRACKER_DIR/bin/jailer" /usr/local/bin/jailer
    
    log "Added to PATH"
}

print_summary() {
    # Get the version we actually downloaded
    INSTALLED_VERSION=$("$FIRECRACKER_DIR/bin/firecracker" --version 2>/dev/null | head -1 || echo "Unknown")
    
    echo ""
    echo "🚀 Firecracker setup completed successfully!"
    echo ""
    echo "📦 Installed version: $INSTALLED_VERSION"
    echo "📁 Installation directory: $FIRECRACKER_DIR"
    echo "🔧 Configuration file: $FIRECRACKER_DIR/config.json"
    echo "📋 Log directory: /var/log/firecracker"
    echo ""
    echo "🌐 Network bridge: fcbr0 (172.16.0.1/24)"
    echo "📦 Available rootfs images:"
    ls -la "$FIRECRACKER_DIR/rootfs/" 2>/dev/null || echo "  (none found)"
    echo ""
    echo "✅ Next steps:"
    echo "  1. Build and run the Rust container manager"
    echo "  2. Create custom VM images with Docker pre-installed"
    echo "  3. Test with: firecracker --help"
    echo ""
    echo "🔧 Useful commands:"
    echo "  - Start manager: systemctl start firecracker-manager"
    echo "  - View logs: journalctl -u firecracker-manager -f"
    echo "  - Cleanup: $FIRECRACKER_DIR/bin/cleanup.sh"
    echo "  - Version check: firecracker --version"
}

main() {
    log "Starting Firecracker setup..."
    
    check_root
    check_arch
    check_kvm
    
    create_directories
    download_firecracker
    download_kernel
    create_basic_rootfs
    setup_networking
    create_systemd_service
    create_helper_scripts
    setup_permissions
    create_config_file
    add_to_path
    
    print_summary
}

# Run main function
main "$@"