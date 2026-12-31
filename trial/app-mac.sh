#!/usr/bin/env bash
set -uxo pipefail
n=0
look() { sleep "${2:-3}"; n=$((n+1)); screencapture -x s.png; sips -s format jpeg -s formatOptions 50 -Z 1400 s.png --out s.jpg >/dev/null; { set +x; } 2>/dev/null; echo "@@SHOT $n-$1 $(base64 -i s.jpg | tr -d '\n')"; set -x; }
ask() { perl -e 'alarm 25; exec @ARGV' osascript "$@" 2>&1; }
swiftc -O trial/app-hand.swift -o ~/hand || exit 1; hand() { ~/hand "$@"; }
here=$PWD
mkdir -p ~/trial
(cd ~/trial && brew install -q qemu >/dev/null 2>&1; bash "$here/trial/app-server.sh" ~/trial) > ~/server.log 2>&1 &
server=$!
(cd ~/trial && npm init -y && npm i playwright) >/dev/null 2>&1; cp trial/app-accept.mjs ~/trial/
cd ~/Downloads || exit 1
ls -R ~/packages; hdiutil attach "$(find ~/packages -name '*.dmg' | head -1)"; cp -R /Volumes/MuseLens*/MuseLens.app /Applications/
xattr -dr com.apple.quarantine /Applications/MuseLens.app
wait $server; tail -3 ~/server.log
seen() { ask -e 'tell application "System Events" to tell process "MuseLens" to get {visible, name of every window}'; }
osascript -e 'tell application "Finder" to close every window'
open /Applications/MuseLens.app; look first-start 15; seen; hand read
hand press Connect; look connect; hand type http://192.168.0.10:8081; hand press 'Ask to connect'; look asked 6; hand read
sleep 170; look asked-3-minutes-later 1; seen; hand read
cd ~/trial; node app-accept.mjs http://192.168.0.10:8081 a-new-password-1 accept; look connected 8; seen; hand read
osascript -e 'tell application "MuseLens" to quit'; sleep 8; pgrep -x MuseLens && echo STILL RUNS
open /Applications/MuseLens.app; look second-start 15; seen
open /Applications/MuseLens.app; look clicked-again 5; seen; hand read
/Applications/MuseLens.app/Contents/Helpers/muselens app status
cut -c1-300 ~/Library/Application\ Support/MuseLens/Operations/logs/app.jsonl
exit 0
