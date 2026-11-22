#!/usr/bin/env bash
set -euo pipefail
printf 'package\tversion\tsource\tcopyright_sha256\tdeclared_license_labels\n'
dpkg-query -W -f='${Package}\t${Version}\t${source:Package}\n' | while IFS="$(printf '\t')" read -r package version source; do
    copyright="/usr/share/doc/$package/copyright"
    if [ ! -f "$copyright" ]; then
        printf '%s\t%s\t%s\tMISSING\tREVIEW REQUIRED\n' "$package" "$version" "$source"
        continue
    fi
    digest=$(sha256sum "$copyright" | cut -d' ' -f1)
    labels=$(sed -n 's/^License: *//p' "$copyright" | sort -u | tr '\n' ';')
    printf '%s\t%s\t%s\t%s\t%s\n' "$package" "$version" "$source" "$digest" "$labels"
done
