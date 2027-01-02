#!/bin/sh
# Makes the signed package list for apt: ./apt-list.sh <folder with .deb files> <new folder>
# .github/workflows/lists.yml runs this and puts the new folder on GitHub Pages.
#
# It needs the private key in APT_SIGNING_KEY. Whoever has that key can publish updates that
# every computer with this list accepts, so it must never be in this repository.
set -eu

address="${APT_ADDRESS:-https://wathon.github.io/mterm}"
packages="$1"
out="$2"
: "${APT_SIGNING_KEY:?is missing. It must contain the private key.}"

GNUPGHOME="$(mktemp -d)"
export GNUPGHOME
trap 'gpgconf --kill all; rm -rf "$GNUPGHOME"' EXIT
printf '%s\n' "$APT_SIGNING_KEY" | gpg --batch --quiet --import

mkdir "$out"
cp "$packages"/*.deb "$out/"
cd -- "$out"
apt-ftparchive packages . > Packages
gzip -9nk Packages
release="$(apt-ftparchive \
    -o APT::FTPArchive::Release::Origin=mterm \
    -o APT::FTPArchive::Release::Label=mterm \
    -o APT::FTPArchive::Release::Architectures=amd64 \
    release .)"
printf '%s\n' "$release" > Release
gpg --batch --yes --clearsign --output InRelease Release
gpg --batch --yes --armor --detach-sign --output Release.gpg Release

# What people download once. The public key is in it, and apt uses that key for this list only.
{
    echo "Types: deb"
    echo "URIs: $address"
    echo "Suites: ./"
    echo "Architectures: amd64"
    echo "Signed-By:"
    gpg --batch --armor --export | sed 's/^$/./; s/^/ /'
} > mterm.sources
