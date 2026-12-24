#!/usr/bin/env bash
# Package a native CI binary and verify installation and ELF dependencies.
set -euo pipefail

binary="$(realpath "$1")"
version="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')"
case "$(uname -m)" in
    x86_64) arch=amd64 ;;
    aarch64) arch=arm64 ;;
    *) echo "Unsupported native architecture" >&2; exit 1 ;;
esac
mkdir -p packaging-stage test-packages
install -m 0755 "${binary}" packaging-stage/cambox
sed 's|__LTBOX_EXEC__|/usr/bin/cambox|g' \
    misc/desktop/io.github.peo1108.CamBox.desktop \
    > packaging-stage/io.github.peo1108.CamBox.desktop
for format in deb rpm; do
    printf '%s\n' "${format}" > packaging-stage/cambox.install-source
    docker run --rm -v "${PWD}:/work" -w /work \
        -e NFPM_ARCH="${arch}" -e NFPM_VERSION="${version}" \
        -e NFPM_RPM_SIGNING_KEY_FILE= -e NFPM_RPM_SIGNING_KEY_ID= \
        ghcr.io/goreleaser/nfpm:v2.49.2 package \
        --config packaging/linux/nfpm.yaml --packager "${format}" \
        --target "/work/test-packages/cambox.${format}"
done

# ldd -r checks symbol versions and relocations without starting Cam Box.
for distro in ubuntu:24.04 debian:13-slim fedora:latest; do
    docker run --rm -v "${PWD}/test-packages:/packages:ro" "${distro}" sh -ceu '
        if command -v apt-get >/dev/null; then
            apt-get -o Acquire::Retries=5 update
            DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=5 install -y /packages/cambox.deb
            test "$(cat /usr/share/cambox/cambox.install-source)" = deb
        else
            dnf install -y /packages/cambox.rpm
            test "$(cat /usr/share/cambox/cambox.install-source)" = rpm
        fi
        test -x /usr/bin/cambox
        ldd -r /usr/bin/cambox > /tmp/cambox-links 2>&1
        cat /tmp/cambox-links
        if grep -E "not found|undefined symbol" /tmp/cambox-links; then
            exit 1
        fi
    '
done
