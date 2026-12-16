#!/bin/sh
# Build prflow for this machine, bundle it into the extension, and package a .vsix
# that works on its own for anyone on the same kind of machine.
set -e
cd "$(dirname "$0")"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64)  target=darwin-arm64 ;;
  Darwin-x86_64) target=darwin-x64 ;;
  Linux-x86_64)  target=linux-x64 ;;
  Linux-aarch64) target=linux-arm64 ;;
  *) echo "Unsupported machine: $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac

cargo build --release --manifest-path ../Cargo.toml
rm -rf bin
mkdir bin
cp ../target/release/prflow "bin/prflow-$target"
chmod 755 "bin/prflow-$target"

rm -f ./*.vsix
npx --yes @vscode/vsce package --allow-missing-repository --target "$target"
echo
echo "Built: $(ls ./*.vsix)"
echo "Install with: code --install-extension $(ls ./*.vsix)"
