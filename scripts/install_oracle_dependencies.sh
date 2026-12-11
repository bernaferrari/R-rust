#!/usr/bin/env bash
set -euo pipefail

# The Ubuntu 24.04 runners also configure third-party feeds. None of the
# oracle dependencies need them, so keep both apt operations Ubuntu-only.
sources=/etc/apt/sources.list.d/ubuntu.sources
if [[ ! -s "$sources" ]]; then
    sources=/etc/apt/sources.list
fi
apt=(sudo apt-get -o "Dir::Etc::sourcelist=$sources" -o Dir::Etc::sourceparts=-)
"${apt[@]}" update
"${apt[@]}" install -y gfortran libbz2-dev libcurl4-openssl-dev libicu-dev \
    liblzma-dev libpcre2-dev libreadline-dev libzstd-dev "$@"
