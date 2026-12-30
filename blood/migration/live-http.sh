#!/bin/sh
set -eu
base=https://developer.r-project.org/inet-tests
exec "${RBLOOD:-./rblood}" --fetch-url "$base/ch11b.dat" \
    --fetch-url "$base/not-found" migration/live-http.R
