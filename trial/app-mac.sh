#!/usr/bin/env bash
set -uxo pipefail
n=0
look() { sleep "${2:-3}"; n=$((n+1)); screencapture -x s.png; sips -s format jpeg -s formatOptions 50 -Z 1400 s.png --out s.jpg >/dev/null; { set +x; } 2>/dev/null; echo "@@SHOT $n-$1 $(base64 -i s.jpg | tr -d '\n')"; set -x; }
ask() { perl -e 'alarm 25; exec @ARGV' osascript "$@" 2>&1; }
sudo dscl . -passwd /Users/runner trial-pass-1
cd ~/Downloads || exit 1
curl -fsSLO https://github.com/patrick-shim/muse-lens/releases/download/0.00.81/MuseLens-0.00.81-mac-arm64.dmg
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" MuseLens-*.dmg   # as a browser marks it
open MuseLens-*.dmg; look dmg 12
ask -e 'tell application "Finder" to duplicate POSIX file "/Volumes/MuseLens/MuseLens.app" to POSIX file "/Applications"'
open /Applications/MuseLens.app & look first-open 10
ask -e 'tell application "System Events" to get name of every process whose visible is true'
ask -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to get name of every button of window 1'
ask -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to click button "Done" of window 1'
look closed
open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension"; look settings 10
cat > press.applescript <<'X'
on run argv
  tell application "System Events" to tell process "System Settings"
    set frontmost to true
    repeat with e in (entire contents of window 1)
      try
        if role of e is "AXButton" and (name of e as text) is (item 1 of argv) then
          try
            perform action "AXScrollToVisible" of e
          end try
          delay 1
          click e
          return "clicked"
        end if
      end try
    end repeat
  end tell
  return "not there"
end run
X
perl -e 'alarm 120; exec @ARGV' osascript press.applescript 'Open Anyway'; look open-anyway 5
ask -e 'tell application "System Events" to get name of every process whose visible is true'
ask -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to get name of every button of window 1'
ask -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to click button "Open Anyway" of window 1'
look asks-password 5
ask -e 'tell application "System Events" to keystroke "trial-pass-1"'; ask -e 'tell application "System Events" to key code 36'
look opened 15
pgrep -fl MuseLens
