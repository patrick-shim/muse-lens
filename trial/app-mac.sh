#!/usr/bin/env bash
set -uxo pipefail
n=0
look() { sleep "${2:-3}"; n=$((n+1)); screencapture -x s.png; sips -s format jpeg -s formatOptions 50 -Z 1400 s.png --out s.jpg >/dev/null; { set +x; } 2>/dev/null; echo "@@SHOT $n-$1 $(base64 -i s.jpg | tr -d '\n')"; set -x; }
sw_vers; spctl --status; csrutil status; id -un
sudo spctl --global-enable; spctl --status
sudo defaults read /Library/Preferences/com.apple.security.GKAutoRearm 2>&1
look desktop
cd ~/Downloads || exit 1
curl -fsSLO https://github.com/patrick-shim/muse-lens/releases/download/0.00.81/MuseLens-0.00.81-mac-arm64.dmg
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" MuseLens-*.dmg   # as a browser marks it
open MuseLens-*.dmg; look dmg 12
ls -la /Volumes/*
v=$(ls -d /Volumes/MuseLens*)
osascript -e "tell application \"Finder\" to duplicate POSIX file \"$v/MuseLens.app\" to POSIX file \"/Applications\"" || cp -R "$v/MuseLens.app" /Applications/
look copied; xattr -l /Applications/MuseLens.app; codesign -dv /Applications/MuseLens.app 2>&1; spctl -a -vv /Applications/MuseLens.app
open /Applications/MuseLens.app; look first-open 10
osascript -e 'tell application "System Events" to get name of every process whose visible is true'
osascript -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to get entire contents of window 1'
osascript -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to click button "Done" of window 1'
look closed
open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension"; look settings 10
osascript -e 'tell application "System Events" to tell process "System Settings" to get entire contents of window 1' | tr ',' '\n' | grep -iE 'button|scroll' | head -60
osascript -e 'tell application "System Events" to key code 119'; look settings-end
