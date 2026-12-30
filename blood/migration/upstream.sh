#!/bin/sh
# Run the pinned scripts from the Blood package. Check exit status only.
# Keep output and guest state isolated from the repository and other runs.
set -eu
cli=${RBLOOD:-./rblood}
helper=${RBLOOD_DRIVER:-./rblood-upstream}
vendor=../tests/upstream-r/vendor
source_tree=${R_SOURCE:-../r-source}
output=${1:-$(mktemp -d)}
mkdir -p "$output"
test -x "$cli"
test -x "$helper"
test -d "$vendor"
test -d "$source_tree/share/texmf"
run_script() {
    case "$1" in
        */gct-foot.R) "$helper" --gc "$1" ;;
        */test-system.R) "$helper" --system "$1" ;;
        *)
            input=$1
            set --
            if [ -n "${R_HTTP_CACHE:-}" ]; then set -- --http-cache "$R_HTTP_CACHE"; fi
            case "$input" in
                */reg-plot-latin1.R)
                    set -- "$@" --import "$source_tree/src/library/graphics/man/text.Rd" /rport/builtin-library/graphics/man/text.Rd ;;
                */reg-examples1.R)
                    set -- "$@" \
                        --import-dir "$source_tree/src/library/stats/demo" /rport/library/stats/demo \
                        --import-dir "$source_tree/src/library/datasets/man" /rport/builtin-library/datasets/man \
                        --import-dir "$source_tree/src/library/utils/man" /rport/builtin-library/utils/man \
                        --import-dir "$source_tree/src/library/grDevices/man" /rport/builtin-library/grDevices/man \
                        --import-dir "$source_tree/src/library/tools/man" /rport/builtin-library/tools/man \
                        --import "$source_tree/doc/NEWS.Rd" /rport/doc/NEWS.Rd \
                        --import "$source_tree/doc/NEWS.3.Rd" /rport/doc/NEWS.3.Rd \
                        --import "$source_tree/doc/KEYWORDS" /rport/doc/KEYWORDS \
                        --import assets/recommended/Matrix/NEWS.Rd /rport/builtin-library/Matrix/NEWS.Rd ;;
                */CRANtools.R)
                    set -- "$@" --import "$source_tree/src/library/tools/man/CRANtools.Rd" /rport/builtin-library/tools/man/CRANtools.Rd
                    if [ -n "${R_HTTP_CACHE:-}" ] && [ -f "$R_HTTP_CACHE/db/index.tsv" ]; then
                        set -- "$@" --http-cache "$R_HTTP_CACHE/db"
                    fi ;;
            esac
            "$cli" "$@" --max-steps 25000000 \
            --import-dir "$vendor" / \
            --import-dir "$source_tree/src/library/graphics/demo" /rport/builtin-library/graphics/demo \
            --import-dir "$source_tree/src/library/stats/demo" /rport/builtin-library/stats/demo \
            --import-dir "$source_tree/src/library/base/man" /rport/builtin-library/base/man \
            --import "$source_tree/src/library/tools/man/testInstalledPackage.Rd" /rport/builtin-library/tools/man/testInstalledPackage.Rd \
            --import-dir "$source_tree/share/texmf" /rport/share/texmf \
            --import "$source_tree/src/library/base/po/R-fr.po" /rport/share/locale/fr/LC_MESSAGES/R-base.po \
            --import "$source_tree/src/library/base/po/fr.po" /rport/share/locale/fr/LC_MESSAGES/R.po \
            --import "$source_tree/src/library/base/po/R-de.po" /rport/share/locale/de/LC_MESSAGES/R-base.po \
            --import "$source_tree/src/library/stats/po/R-de.po" /rport/share/locale/de/LC_MESSAGES/R-stats.po \
            --import "$source_tree/doc/COPYING" /rport/doc/COPYING "$input" ;;
    esac
}
failed=0
total=0
for script in "$vendor"/*.R; do
    file=$(basename "$script")
    total=$((total+1))
    if run_script "$script" >"$output/$file.out" 2>"$output/$file.err"; then
        printf 'ok\t%s\n' "$file"
    else
        failed=$((failed+1))
        printf 'failed\t%s\n' "$file"
        tail -n 1 "$output/$file.err"
    fi
done
printf '%s/%s exited successfully. Logs in %s\n' "$((total-failed))" "$total" "$output"
test "$failed" = 0
