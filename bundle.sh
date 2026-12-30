#!/bin/zsh
# Builds target/bundle/Yono.app with Rune's bundler. Extra arguments go to `rune bundle`,
# such as --format dmg, or --sign-identity with a Developer ID to share the app.
# Without an identity it signs with a key made for this Mac (signing.sh).
set -e
cd ${0:h}
./setup.sh
rune=target/tools/bin/rune
if [[ ! -x $rune ]]; then
  rev=$(sed -n 's/^rune = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
  cargo install --quiet --locked --git https://github.com/anomalyco/rune --rev $rev --root target/tools rune-cli
fi
[[ "$*" == *--sign-identity* ]] || { ./signing.sh; set -- --sign-identity "Yono Local Signing" "$@" }
# The bundler doesn't look at this variable, and would pack whatever is in target/release.
[[ -z $CARGO_TARGET_DIR ]] || set -- --target-dir $CARGO_TARGET_DIR "$@"
# Rust and C++ write the folders of this Mac into the app. Only the part after the home folder is of use.
export RUSTFLAGS="--remap-path-prefix $HOME=~ $RUSTFLAGS"
export CFLAGS="-ffile-prefix-map=$HOME=~ $CFLAGS" CXXFLAGS="-ffile-prefix-map=$HOME=~ $CXXFLAGS"
$rune bundle --no-default-features --out-dir target/bundle --entitlements assets/Yono.entitlements "$@"
