#!/bin/zsh
# Puts the version in Cargo.toml on GitHub, where every Yono finds it: ./release.sh "What is new"
# With --dry-run it only makes the files, in target/release-files. Sign with the same key each time (see signing.sh):
# Yono takes no update signed with another one.
set -e
cd ${0:h}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=target/release-files
if [[ $1 != --dry-run ]]; then
  [[ -n $1 ]] || { print -u2 'usage: ./release.sh "What is new" | --dry-run'; exit 2 }
  [[ -z "$(git status --porcelain)" ]] || { print -u2 "Commit your changes first."; exit 1 }
  git fetch --quiet origin
  [[ $(git rev-parse HEAD) == $(git rev-parse origin/main) ]] || { print -u2 "Push main first."; exit 1 }
fi
rm -rf $out
mkdir -p $out
./bundle.sh --format app --format dmg
app=target/bundle/Yono.app
[[ $(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" $app/Contents/Info.plist) == $version ]] || { print -u2 "The app isn't $version."; exit 1 }
codesign --verify --strict --deep $app
if strings -a $app/Contents/MacOS/yono | grep -q "$HOME"; then print -u2 "The app names your home folder."; exit 1; fi
mv target/bundle/yono-macos-aarch64.dmg $out/Yono.dmg
ditto -c -k --keepParent $app $out/Yono.zip
print -r -- "{\"version\":\"$version\",\"bytes\":$(stat -f %z $out/Yono.zip),\"blob\":\"$(git hash-object $out/Yono.zip)\"}" > $out/update.json
print "$version is ready in $out"
[[ $1 == --dry-run ]] || gh release create v$version $out/Yono.dmg $out/Yono.zip $out/update.json --target "$(git rev-parse HEAD)" --title "Yono $version" --notes "$1"
