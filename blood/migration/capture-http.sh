#!/bin/sh
# Optional fixture acquisition only. Guest code cannot add hosts or read the network.
set -eu
out=${1:?usage: capture-http.sh NEW_DIRECTORY}
mkdir "$out"
i=0
capture() {
    i=$((i+1))
    fields=$(curl --silent --show-error --location --proto '=http,https' \
        --max-time 90 --max-filesize 33554432 --dump-header "$out/$i.headers" \
        --output "$out/$i.body" --write-out '%{response_code}\t%{remote_ip}' "$1")
    status=${fields%%[!0-9]*}
    if [ "${2:-200}" != any ] && [ "$status" != "${2:-200}" ]; then
        echo "HTTP $status for $1" >&2
        exit 1
    fi
    printf '%s\t%s\n' "$1" "$fields" >>"$out/index.partial"
}
capture https://cran.r-project.org/
capture https://cran.r-project.org/src/contrib/PACKAGES.gz
capture https://cloud.r-project.org/src/base/THANKS
capture https://developer.r-project.org/inet-tests/ch11b.dat
capture https://developer.r-project.org/inet-tests/not-found 404
capture https://developer.r-project.org/
capture https://cran.r-project.org/web/packages
capture http://cran.r-project.org/
capture http://developer.r-project.org/inet-tests/ch11b.dat
capture http://www.stats.ox.ac.uk/pub/datasets/csb/ch11b.dat
# The headers example inspects the response even when the server denies access.
capture http://bugs.r-project.org/ any
mv -f "$out/index.partial" "$out/index.tsv"

# Keep the larger compressed databases out of unrelated guest sessions.
out=$out/db
mkdir "$out"
i=0
capture https://cran.r-project.org/web/packages/packages.rds
capture https://cran.r-project.org/web/checks/check_results.rds
capture https://cran.r-project.org/web/checks/check_details.rds
capture https://cran.r-project.org/web/checks/check_issues.rds
mv -f "$out/index.partial" "$out/index.tsv"
