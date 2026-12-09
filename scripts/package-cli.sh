#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
binary="$root/target/release/polyclaved"
out_dir=dist
version=
build=false
while (($#)); do
  case "$1" in
    --binary|--out-dir|--version)
      (($# >= 2)) || { echo "Missing value for $1" >&2; exit 1; }
      case "$1" in
        --binary) binary=$2 ;;
        --out-dir) out_dir=$2 ;;
        --version) version=$2 ;;
      esac
      shift 2 ;;
    --build) build=true; shift ;;
    *) echo "Unknown option: $1" >&2; exit 1 ;;
  esac
done
if $build; then
  (cd "$root" && cargo build --release --locked -p polyclaved --bin polyclaved)
fi
if [[ -z $version ]]; then
  version=$(awk '/^\[workspace.package\]/{in_package=1; next} /^\[/{in_package=0} in_package && /^version[[:space:]]*=/{gsub(/"/, "", $3); print $3; exit}' "$root/Cargo.toml")
fi
[[ $version =~ ^[a-zA-Z0-9][a-zA-Z0-9._+-]*$ ]] || { echo 'Invalid version' >&2; exit 1; }
os=$(uname -s | tr '[:upper:]' '[:lower:]')
arch=$(uname -m)
name="polyclave-cli-$version-$os-$arch"
mkdir -p "$out_dir"
out_dir=$(cd "$out_dir" && pwd)
stage=$(mktemp -d "$out_dir/.polyclave-package.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/bin"
cp "$binary" "$stage/$name/bin/polyclaved"
chmod 0755 "$stage/$name/bin/polyclaved"
printf '%s\n' '#!/usr/bin/env bash' 'set -euo pipefail' 'dir=$(cd "$(dirname "$0")" && pwd)' 'destination="${PREFIX:-$HOME/.local}/bin"' 'mkdir -p "$destination"' 'cp "$dir/bin/polyclaved" "$destination/polyclaved"' 'chmod 0755 "$destination/polyclaved"' > "$stage/$name/install.sh"
chmod 0755 "$stage/$name/install.sh"
printf '%s\n' 'Run polyclaved setup to configure your MCP clients.' > "$stage/$name/README.txt"
tar -czf "$out_dir/$name.tar.gz" -C "$stage" "$name"
if [[ $os == darwin ]]; then
  (cd "$out_dir" && shasum -a 256 "$name.tar.gz" > SHA256SUMS)
else
  (cd "$out_dir" && sha256sum "$name.tar.gz" > SHA256SUMS)
fi
