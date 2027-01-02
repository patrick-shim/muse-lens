# 2. Install the app and get your first photos

*[한국어](ko/app.md)*

The [server](server.md) has to be running. Get the app from the [newest release](https://github.com/patrick-shim/muse-lens/releases/latest).
If **Computers** on the server screens has a button for getting the app, that is the same one.

The app has no signature that Apple or Microsoft checked, so your computer stops it when you open it for the first
time. You allow it once, as described below. **Only do so for a file from one of these two places.** Delete a file from anywhere
else and get it again.

## On a Mac

1. Open `MuseLens-…-mac-arm64.dmg` and move MuseLens into the Applications folder.
2. Open MuseLens in the Applications folder. Your Mac says that it was not opened. Click **Done**, not **Move to Trash**.
3. Go to **System Settings → Privacy & Security** and scroll to the very end. At **Security** it says that MuseLens was
   blocked. Click **Open Anyway**.
4. A second message asks whether you want to open it. Click **Open Anyway** there as well. **Do not press Enter:** the marked
   button is **Move to Trash**. Then enter the password of your Mac. The account has to be an administrator of the Mac.

From then on MuseLens opens as any other app. You can eject the MuseLens disk on your desktop and delete the file that you got.

**Open Anyway** is only there for about an hour after you tried to open the app. If it is missing, go back to step 2.
([What Apple says](https://support.apple.com/guide/mac-help/open-a-mac-app-from-an-unidentified-developer-mh40616/mac))

## On Windows

1. Open `MuseLens-Windows-Setup.exe`. It is the same file for Intel, AMD and ARM. If your browser holds the download
   back, choose there to keep the file.
2. If "Windows protected your PC" appears, click **More info**, then **Run anyway**.
3. Click **Install**. The app opens when it is installed. It needs no administrator, and is installed only for the user who is
   signed in.

If there is no **Run anyway** and **Smart App Control** blocked it, the app cannot simply be installed on that PC. Smart App
Control has no way to allow a single app, and turning it off weakens the protection of the whole PC. If you still want to, read
[what Microsoft says](https://support.microsoft.com/en-us/windows/security/threat-malware-protection/smart-app-control-frequently-asked-questions)
first. Installing the app on another computer is safer.

## Connect to the server

1. Click **Connect** in the app, enter the address of the server and click **Ask to connect**. It is the address that
   opens the server in your browser, for example `http://192.168.0.10:8081`.
2. The app shows a number with six digits.
3. Open **Computers** on the server screens in your browser. If you see **the same number**, click **Accept**. Decline
   if the number differs or you do not know the computer. A request waits for 10 minutes.

Once connected, the app gets its settings from the server. There is nothing else to set up.

## Get your first photos

1. Click **Add a profile** and enter the name of the account on the social platform and of the folder for its photos.
2. Choose that profile in **Collection** and click **Get new photos**.
3. The first time, the login page of the platform opens inside the app. Sign in yourself, and the app continues. Your password
   goes to the platform only. The app and the server do not keep it.
4. The photos appear in **Collection** in the app and in the **Gallery** on the server screens, and they are in the photo folder.

## Good to know

- **It takes its time.** To protect your account, the app rests between photos and gets only so many a day. The screen tells
  when it continues. It collects from 8:00 to 22:00, and each computer begins at a time of its own between 8:00 and 10:00.
  Click **Start now** to begin the day at once.
  You can change **Daily limit** and choose shorter **Collecting hours** at **Settings → Collection**.
- **You can close the window.** The app keeps collecting. Open it again from its icon in the menu bar (Mac) or the notification
  area (Windows). Choose **Quit** there to end it.
- **It continues after a restart.** When you sign in to your computer, the app starts by itself and continues what it was
  doing, just as when you open the lid again. Work that you paused waits until you click **Continue**. You can turn this off at
  **Settings → Collection**.
- **Only photos with people in them are saved.** You can change the rule in **Settings**, and also look at the photos that were not saved.
- **Schedules:** choose several profiles in **Profiles** to have them collected at regular times. They take
  turns: at each turn the app opens up to 50 posts of a profile, the new ones first, and goes on to the next profile. The
  older posts that are left follow at later turns, and none is lost.
- **Captions are optional.** If a computer has [Ollama](https://ollama.com) and a model that can see pictures, start them at
  **Captions** in the app. Each photo then gets a short text about what is in it.
- **The app also has a command, `muselens`,** which does what the window does. Open a new terminal and type
  `muselens app status`, or `muselens app --help` for all it can do. On a Mac, make it known to the terminal once. It asks for the
  password of your Mac:

  ```sh
  sudo mkdir -p /usr/local/bin && sudo ln -sf /Applications/MuseLens.app/Contents/Helpers/muselens /usr/local/bin/muselens
  ```

Next: [Look after it](care.md)
