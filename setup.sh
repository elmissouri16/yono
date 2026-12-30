#!/bin/zsh
# Puts cmake, which builds the large model's engine, into target/tools: the one on this Mac, or a copy only for Yono.
set -e
cd ${0:h}
mkdir -p target/tools/bin
cmake=target/tools/bin/cmake
[[ -x $cmake ]] && exit
if (( $+commands[cmake] )); then
  ln -sf $commands[cmake] $cmake
else
  python3 -m venv target/tools/cmake
  target/tools/cmake/bin/pip install --quiet --disable-pip-version-check cmake==4.2.1
  ln -sf ../cmake/bin/cmake $cmake
fi
