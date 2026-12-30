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
sudo sysadminctl -addUser ann -fullName Ann -password aaaaaaaa -admin; dscl . -authonly ann aaaaaaaa && echo PASSWORD FITS
cd ~/Downloads || exit 1
curl -fsSLO https://github.com/patrick-shim/muse-lens/releases/download/0.00.81/MuseLens-0.00.81-mac-arm64.dmg
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" MuseLens-*.dmg   # as a browser marks it
open MuseLens-*.dmg; look dmg 12
hand drag MuseLens Applications; look dragged 12; ls -la /Applications | grep Muse || { echo NOT DRAGGED; ask -e 'tell application "Finder" to duplicate POSIX file "/Volumes/MuseLens/MuseLens.app" to POSIX file "/Applications"'; }; xattr -l /Applications/MuseLens.app
open /Applications/MuseLens.app & look first-open 10
ask -e 'tell application "System Events" to get name of every process whose visible is true'
ask -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to get name of every button of window 1'
ask -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to click button "Done" of window 1'
look closed
open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension"; look settings 10
hand wheel 800 500 60; look settings-end; hand read | tail -25
hand press 'Open Anyway'; look open-anyway 15; hand read | grep -vE '^[0-9]+,[0-9]+ .{1,3}$' | head -40
hand press 'Open Anyway' left; look asks-password 6; hand read | grep -iE 'password|user|enter|allow|modify'
hand key 48 shift; sleep 1; hand key 0 command; hand type ann; hand key 48; sleep 1; sleep 1; hand type aaaaaaaa; sleep 1; look password-typed 1; hand key 36; look opened 20; pgrep -fl MuseLens | head -3
hand read
if hand read | grep -q administrator; then echo SECOND TRY; hand key 0 command; sleep 1; hand type aaaaaaaa; sleep 1; look password-again 1; hand press OK; look opened-again 15; hand read; fi
hand press 'Move to Applications Folder' && look moved 10
wait $server; cat ~/server.log | tail -40; pgrep -fl MuseLens | head -2
osascript -e 'tell application "System Settings" to quit' -e 'tell application "Finder" to close every window'
look app; hand read
hand read | grep -q administrator && { echo NOT ALLOWED; hand press Cancel; sleep 3; pkill -x MuseLens; sleep 2; xattr -dr com.apple.quarantine /Applications/MuseLens.app; open /Applications/MuseLens.app; look allowed 15; hand read; }
ask -e 'tell application "System Events" to tell process "MuseLens" to get {visible, name of every window}'
/Applications/MuseLens.app/Contents/Helpers/muselens app language en; open /Applications/MuseLens.app; look clicked-again 6; hand read
hand press 'Connect'; look connect; hand read
hand type http://192.168.0.10:8081; look typed; hand press 'Ask to connect|연결 요청'; look asked 6; hand read
cd ~/trial; w() { node app-accept.mjs http://192.168.0.10:8081 a-new-password-1 "$1"; }
w accept; look connected 3; open /Applications/MuseLens.app; look connected-raised 6; hand read
hand press 'Add a profile|프로필 추가' || hand press 'Add a profile' in; look add-profile; hand read
hand type instagram; hand key 48; look named 2; hand press 'Add|추가|Next|Save' ; look added 8; hand read
open /Applications/MuseLens.app; sleep 3; hand press Collection; look collection; hand press 'Get new photos|새 사진 받기'; look login 40; hand read
sleep 20; sleep 40; look login-later; hand read; hand press 'Open it yourself'; look login-own 25; hand read
open -a Terminal; sleep 5; hand type 'muselens app status'; hand key 36; look command 10; hand read
zsh -lic 'which muselens'; m=/Applications/MuseLens.app/Contents/Helpers/muselens; $m --language en app status; ls ~/Library/Application\ Support/MuseLens/Operations/logs
for f in ~/Library/Application\ Support/MuseLens/Operations/logs/*.jsonl; do echo "== $f"; tail -40 "$f" | cut -c1-400; done
curl -sSI -m 20 https://www.instagram.com/accounts/login/ | head -5
exit 0
