#!/bin/zsh
# Renders every screen and pill state to PNGs, without opening a window: ./shots.sh [FOLDER]
set -e
out=${1:-target/shots}
mkdir -p $out
bin=target/debug/yono
for theme in light dark; do
  for scene in history languages languages-one languages-fetching first-run half-allowed shortcut-refused words words-offers replacements apps apps-none apps-menu settings settings-menu settings-fetching settings-failed settings-accurate update settings-update; do
    $bin --snap $out/$scene-$theme.png --scene $scene --theme $theme --settle > /dev/null &
  done
  $bin --snap $out/empty-$theme.png --theme $theme --settle > /dev/null &
  wait
done
for scene in opening listening transcribing notice; do
  $bin --window yono-pill --snap $out/pill-$scene.png --scene $scene --settle > /dev/null &
done
wait
