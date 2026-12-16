#!/bin/sh
set -eu

# Run from the repository root with the release tag as the sole argument.
[ "$#" -eq 1 ] || { echo "Usage: $0 v<version>" >&2; exit 1; }
tag=$1
version=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(p["version"] for p in d["packages"] if p["name"] == "shell-modoro"))')
[ "$tag" = "v$version" ] || { echo "Tag must equal v$version" >&2; exit 1; }
target=x86_64-unknown-linux-musl
name="shell-modoro-$tag-$target"
cargo build --locked --release --target "$target"
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT HUP INT TERM
mkdir -p "$staging/$name/skills/shell-modoro" dist
cp "target/$target/release/shell-modoro" "$staging/$name/"
if readelf -l "$staging/$name/shell-modoro" | grep -q INTERP; then
    echo "Release binary requires a dynamic interpreter" >&2
    exit 1
fi
cp LICENSE "$staging/$name/"
cp skills/shell-modoro/SKILL.md "$staging/$name/skills/shell-modoro/"
[ "$("$staging/$name/shell-modoro" --version)" = "shell-modoro $version" ]
"$staging/$name/shell-modoro" --help > /dev/null
"$staging/$name/shell-modoro" --data-dir "$staging/profile" task list --json > /dev/null
tar --sort=name --mtime="@$(git log -1 --format=%ct)" --owner=0 --group=0 --numeric-owner -C "$staging" -cf - "$name" | gzip -n > "dist/$name.tar.gz"
(cd dist && sha256sum "$name.tar.gz" > SHA256SUMS)
