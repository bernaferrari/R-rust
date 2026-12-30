#!/bin/sh
# Supply each runtime fixture's documented inputs inside an isolated guest.
set -eu
cli=${RBLOOD:-./rblood}
helper=${RBLOOD_DRIVER:-./rblood-upstream}
guest=crates/r-runtime/tests/fixtures
root=../$guest
output=${1:-$(mktemp -d)}
mkdir -p "$output"
test -x "$cli"
test -x "$helper"
test -d "$root"
run_fixture() {
    case "$1" in
        */bfgs-native-callback-oracle.R) "$helper" --bfgs "$1" ;;
        */bytecode-string-cow-public-contract.R)
            "$cli" --import "$root/gnu-bytecode-string-literals.rds" /functions.rds \
                --import "$1" /contract.R -e 'functions <- readRDS("/functions.rds"); source("/contract.R")' ;;
        */generate-compiled-closures.R|*/generate-loess-native-outputs.R)
            "$cli" --import "$root/loess-native-outputs-input.R" "/home/r/$guest/loess-native-outputs-input.R" "$1" ;;
        *) "$cli" "$1" ;;
    esac
}
total=0
failed=0
for script in "$root"/*.R; do
    file=$(basename "$script")
    total=$((total+1))
    if run_fixture "$script" >"$output/$file.out" 2>"$output/$file.err"; then
        printf 'ok\t%s\n' "$file"
    else
        failed=$((failed+1))
        printf 'failed\t%s\n' "$file"
        tail -n 1 "$output/$file.err"
    fi
done
echo "$((total-failed))/$total exited successfully"
test "$failed" -eq 0
