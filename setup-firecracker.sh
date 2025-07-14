#!/bin/bash

# Simple Firecracker Binary Download Script
set -e

# Colors for output
GREEN='\033[0;32m'
RED='\033[0;31m'
NC='\033[0m'

log_info() {
    echo -e "${GREEN}[INFO]${NC} $1"
}

log_error() {
    echo -e "${RED}[ERROR]${NC} $1"
}

# Get architecture
ARCH="$(uname -m)"

# Validate architecture
if [[ "$ARCH" != "x86_64" && "$ARCH" != "aarch64" ]]; then
    log_error "Unsupported architecture: $ARCH"
    log_error "Firecracker supports x86_64 and aarch64 only"
    exit 1
fi

log_info "Detected architecture: $ARCH"

# Download latest Firecracker release
log_info "Fetching latest Firecracker release..."

release_url="https://github.com/firecracker-microvm/firecracker/releases"
latest=$(basename $(curl -fsSLI -o /dev/null -w %{url_effective} ${release_url}/latest))

log_info "Latest version: $latest"
log_info "Downloading Firecracker binary..."

# Download and extract
curl -L ${release_url}/download/${latest}/firecracker-${latest}-${ARCH}.tgz | tar -xz

# Move binary to current directory
mv release-${latest}-${ARCH}/firecracker-${latest}-${ARCH} firecracker
chmod +x firecracker

# Also extract jailer if you need it
mv release-${latest}-${ARCH}/jailer-${latest}-${ARCH} jailer
chmod +x jailer

# Clean up
rm -rf release-${latest}-${ARCH}

log_info "Download complete!"
log_info "Firecracker binary: ./firecracker"
log_info "Jailer binary: ./jailer"
log_info "Version: $latest"

log_info "\n\nDownloading kernel and rootfs \n\n"

# Download kernel and rootfs
ARCH="$(uname -m)"
release_url="https://github.com/firecracker-microvm/firecracker/releases"
latest_version=$(basename $(curl -fsSLI -o /dev/null -w %{url_effective} ${release_url}/latest))
CI_VERSION=${latest_version%.*}

# Download kernel
latest_kernel_key=$(curl -s "http://spec.ccfc.min.s3.amazonaws.com/?prefix=firecracker-ci/$CI_VERSION/$ARCH/vmlinux-&list-type=2" \
    | grep -oP "(?<=<Key>)(firecracker-ci/$CI_VERSION/$ARCH/vmlinux-[0-9]+\.[0-9]+\.[0-9]{1,3})(?=</Key>)" \
    | sort -V | tail -1)

wget "https://s3.amazonaws.com/spec.ccfc.min/${latest_kernel_key}"

# Download rootfs  
latest_ubuntu_key=$(curl -s "http://spec.ccfc.min.s3.amazonaws.com/?prefix=firecracker-ci/$CI_VERSION/$ARCH/ubuntu-&list-type=2" \
    | grep -oP "(?<=<Key>)(firecracker-ci/$CI_VERSION/$ARCH/ubuntu-[0-9]+\.[0-9]+\.squashfs)(?=</Key>)" \
    | sort -V | tail -1)

ubuntu_version=$(basename $latest_ubuntu_key .squashfs | grep -oE '[0-9]+\.[0-9]+')
wget -O "ubuntu-$ubuntu_version.squashfs.upstream" "https://s3.amazonaws.com/spec.ccfc.min/$latest_ubuntu_key"

# Convert to ext4
unsquashfs "ubuntu-$ubuntu_version.squashfs.upstream"
truncate -s 400M "ubuntu-$ubuntu_version.ext4"
sudo mkfs.ext4 -d squashfs-root -F "ubuntu-$ubuntu_version.ext4"

log_info "Downloaded:"
log_info "Kernel: $(ls vmlinux-* | tail -1)"
log_info "Rootfs: ubuntu-$ubuntu_version.ext4"
