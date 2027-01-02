#!/bin/sh
# Makes the signed package list for dnf: ./dnf-list.sh <folder with .rpm files> <new folder>
# .github/workflows/lists.yml runs this and puts the new folder on GitHub Pages.
#
# It needs the private key in APT_SIGNING_KEY, the same one as for apt. Whoever has that key
# can publish updates that every computer with this list accepts, so it must never be in this
# repository.
set -eu

address="${DNF_ADDRESS:-https://wathon.github.io/mterm/dnf}"
packages="$1"
out="$2"
: "${APT_SIGNING_KEY:?is missing. It must contain the private key.}"

GNUPGHOME="$(mktemp -d)"
export GNUPGHOME
trap 'gpgconf --kill all; rm -rf "$GNUPGHOME"' EXIT
printf '%s\n' "$APT_SIGNING_KEY" | gpg --batch --quiet --import
key="$(gpg --batch --list-secret-keys --with-colons | sed -n 's/^fpr:*\([0-9A-F]*\):.*/\1/p' | head -n 1)"

mkdir "$out"
cp "$packages"/*.rpm "$out/"
cd -- "$out"
# dnf checks the packages as well as the list. Ubuntu's rpmsign does not find gpg by itself.
rpmsign --define "__gpg $(command -v gpg)" --define "_gpg_name $key" --addsign ./*.rpm
createrepo_c --quiet .
gpg --batch --yes --armor --detach-sign --output repodata/repomd.xml.asc repodata/repomd.xml
gpg --batch --armor --export > mterm.asc

# What people download once.
cat > mterm.repo <<END
[mterm]
name=mterm
baseurl=$address
enabled=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=$address/mterm.asc
END
