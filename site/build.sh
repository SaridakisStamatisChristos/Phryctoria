#!/usr/bin/env bash
# Put the public pages together in _site. Run web-drill/build.sh first.
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf _site && mkdir -p _site/simulator
cp site/index.html _site/
cp -r site/real _site/real
cp -r web-drill/dist _site/drill
cp -r demo _site/demo
cp simulator/index.html simulator/sim.js simulator/ui.js _site/simulator/
touch _site/.nojekyll
