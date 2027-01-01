#!/bin/sh
# Builds the core network and, for tests, a simulated base station and phone.
# Ubuntu 24.04. The programs keep their own licences and are not part of this one.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
SRC=${1:-/opt/src}
apt-get update
apt-get install -y git cmake meson ninja-build gcc g++ flex bison pkg-config iproute2 nftables libsctp-dev lksctp-tools \
  libmongoc-dev libbson-dev libtalloc-dev libyaml-dev libnghttp2-dev libmicrohttpd-dev libcurl4-gnutls-dev \
  libgnutls28-dev libgcrypt20-dev libssl-dev libidn-dev
mkdir -p "$SRC" && cd "$SRC"
[ -d open5gs ] || git clone --depth 1 -b v2.8.0 https://github.com/open5gs/open5gs
[ -d UERANSIM ] || git clone --depth 1 -b v3.4.0 https://github.com/aligungr/UERANSIM
fix() { # apply a patch once
  git apply --reverse --check "$1" 2>/dev/null || git apply "$1"
}
(cd open5gs && fix "$HERE/require-encryption.patch" &&
  meson setup build --prefix=/opt/open5gs --buildtype=release && ninja -C build install)
(cd UERANSIM && fix "$HERE/../../tests/cell5g/foreign-network.patch" &&
  cmake -G Ninja -B build -DCMAKE_BUILD_TYPE=Release . && ninja -C build)
