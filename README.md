# ALR

[![ALR: Android apps on Linux. App screens fly out of an empty phone.](assets/hero.webp)](https://toeeshchaudhary.github.io/alr/)

ALR runs unmodified APKs as ordinary Linux processes, on Android 16's own runtime and framework code. What a phone
would add around them (screen, GPU, sound, touch, network, Google services) comes from your desktop. Apps made only
for ARM phones run too, through ALR's own translator.

```sh
alr install markor              # from F-Droid
alr run net.gsantner.markor     # opens in a window
```

[What runs](#what-runs) · [Set up](#set-up) · [Use](#use) · [Google Play](#google-play) · [Settings](#settings) ·
[When something breaks](#when-something-breaks) · [How it works](#how-it-works) · [Limits](#limits) · [To do](#to-do)

> **Version 0.1, under development.** Built and tested on one computer: Arch Linux, Hyprland, Ryzen 3 3300X, GTX 1060.
> Other GPUs and distributions should work but have not been tried. Reports are welcome.

## What runs

![Frames from 26 Android apps running in ALR](assets/apps.webp)

| | |
|---|---|
| **Everyday apps** | Aegis, AntennaPod, AnkiDroid, Breezy Weather, DAVx⁵, DuckDuckGo, KeePassDX, KOReader, LibreTorrent, Librera, Markor, Organic Maps, OsmAnd, Pachli, Termux, Tusky, VLC |
| **Open-source games** | Luanti, Mindustry, Shattered Pixel Dungeon, Unciv |
| **Zenless Zone Zero** | ARM-only Unity game. Login and open world at 1080p on highest settings, 60 fps standing and 54 to 59 running |
| **Torch Client** | ARM-only game drawn with Vulkan |
| **YouTube** | Home, search, video with sound, full screen. Google ends playback after about 40 seconds |
| **App stores** | F-Droid and Aurora Store. F-Droid installs and opens apps from inside its own app |
| **Google Play** | New: Google's own store signs in, searches, downloads and installs. Tried with one free app so far (VLC); buying is untested |
| **Not yet** | Firefox crashes while starting |

![Zenless Zone Zero in ALR, open world at 1080p](site/img/zzz.webp)

On 26 December 2026, 378 of 396 apps from F-Droid started, drew and stayed up through some seconds of swipes and taps.
Ten others close themselves, most because the test refuses them a permission such as the camera. Eight stop: they need
a flash or Bluetooth, have no screen of their own, lack a class they use, or got closed by one of the test's taps.
Not every feature of each app has been tried.

## Set up

**You need** an x86-64 Linux desktop with Wayland, a Vulkan driver and about 10 GB of free space. On Arch:

```sh
sudo pacman -S --needed rust rust-src gcc jdk-openjdk python curl e2fsprogs vulkan-headers vulkan-icd-loader
```

On other distributions: Rust with `rust-src`, GCC, a JDK, Python 3, `curl`, `e2fsprogs`, and the Vulkan headers and loader.

**Then one script.** It downloads Google's public Android 16 image (0.8 GB) and builds ALR against it. It does not need
root, and what it makes stays in `~/.cache/alr` and `alr/target`.

```sh
git clone https://github.com/toeeshchaudhary/alr.git && cd alr
scripts/setup.sh
export PATH="$PWD/alr/target/release:$PATH"
```

`alr doctor` tells you whether your computer has what ALR needs.

## Use

```sh
alr search markdown notes                          # looks on F-Droid
alr install markor                                 # downloads from F-Droid, adds a menu entry
alr install app.apk                                # a file of your own
alr install --splits base.apk config.arm64_v8a.apk # an app that comes in parts
alr run net.gsantner.markor
alr update                                         # everything that came from F-Droid
alr list
alr uninstall net.gsantner.markor                  # keeps its data; --purge removes that too
```

`alr run` picks what the app needs: the GPU, sound, the network if the app declares it, and Tachyon
if it only ships ARM64 code. One app runs at a time.

### F-Droid

[F-Droid](https://f-droid.org) has about 5,000 free apps. Use it from the terminal, or through its own app.

| | |
|---|---|
| `alr search <words>` | Apps that run here. `[installed]` marks those you have |
| `alr show <app>` | Version, size, licence, description, and what F-Droid warns about |
| `alr install <app>...` | By name (`markor`) or package (`net.gsantner.markor`) |
| `alr update [<package>...]` | Installs newer versions. Data is kept |

ALR takes the version made for your processor and leaves test versions out. The list of apps must be signed with
F-Droid's key, and each APK must match it, before the usual check of the app's own signature. The list is fetched
again after a day (25 MB) and kept in `~/.cache/alr/fdroid`.

For the app instead:

```sh
alr install org.fdroid.fdroid
alr run org.fdroid.fdroid
```

Pressing Install in F-Droid works as on a phone. ALR checks the APK's signature and asks you in a
panel drawn over the window, which the app can neither see nor click. The new app is then also in your
desktop's menu. Pressing Open closes the store and starts the app.

### Keys

| | |
|---|---|
| Mouse | touch |
| Keyboard | types into the app |
| Swipe in from the left or right edge | back |
| Swipe up from the bottom edge | home: minimises the window, where the desktop can do that |
| `Esc` | back |
| `F1` | edit on-screen controls: bind keys, mouse and gamepad to places on the screen; edge swipes on or off; frame rate overlay on or off (after `scripts/fetch-mangohud.sh`) |
| `F2` | controls on or off |
| `F3` | the app's log over its picture, newest lines last |

### Google services

ALR contains no Google code. Apps that need Google Play services can use
[microG](https://microg.org), which runs unmodified in processes of its own. `alr play install` fetches it along with
Google Play. Apps made for Google's services then get it by themselves; `alr config <app> google=false` leaves it out for
one app. To use a microG of your own instead:

```sh
alr config microg=/path/to/com.google.android.gms.apk microg_sha256=$(sha256sum /path/to/com.google.android.gms.apk | cut -d' ' -f1)
```

**Sign in with Google** works from other apps too. The app's button opens a second window with Google's accounts, and
adds one if there is none. You choose, the window closes, and the app gets what Google issued for it: a token for that
app, never your login.

- The window is a sandbox of its own. The app cannot see into it, answer in it, or read the account.
- microG tells Google which app is asking. ALR takes that from the installed package and its signature, not from the app.
- New: a real Google account has signed in to one real app this way. Other apps are untried.
- Apps that renew access in the background may ask you again. Apps that insist on Play Integrity still refuse.

### Google Play

```sh
alr play install    # once: microG and the Play Store
alr play            # open the store, and sign in on Google's page the first time
```

`alr play install` downloads microG from its makers (109 MB) and takes the store from the Android 16 emulator image that
Google offers for download (1.8 GB). It checks both signatures. It needs about 6 GB of free space
while it works and deletes the image afterwards.

```sh
alr play signin     # another go at signing in
alr play signout    # forget the account and the store's data
```

Install in the store works as on a phone, except that ALR asks you before anything goes in. Open starts the new app and
closes the store.

- **Your account stays with microG and the store.** It is kept in a folder that is only there for microG's sign-in window
  and a Play Store signed by Google. Every other app gets a microG without an account. This rests on the sandbox, see
  [Isolation](#isolation); a second Google account for this is the careful choice.
- **Google sees an uncertified device.** It may ask you to register it at
  [google.com/android/uncertified](https://www.google.com/android/uncertified), and hides apps that insist on a certified one.

## Settings

`alr config` shows every setting, its value and where that value comes from.

```sh
alr config memory=6144                             # for all apps
alr config com.example.game size=1920x1080         # for one app
alr config com.example.game size=                  # back to normal
```

`alr settings` puts them all on one screen in the terminal, beside a phone that shows what they do: it turns when you give
it a wide screen, and its icon grows with the density. Up and down go through the settings, left and right through your apps, `/` finds one. `Enter`
changes, `-` and `+` step numbers, `Del` or `Backspace` resets one. `alr settings com.example.game` starts at one app. Every
change is saved at once and counts from the app's next start. The phone and the
icons need a terminal that can show pictures, such as foot, kitty or Ghostty, at 90 by 26 characters or more. In others you
get the list alone.

They are kept in `~/.config/alr/config.toml`, which you can also edit:

```toml
[default]
memory = 6144

["com.example.game"]
size = "1920x1080"
mangohud = true
```

| Setting | Built in | |
|---|---|---|
| `size` | phone | Screen in pixels. Empty: 720x1600, turned the way the app wants |
| `density` | from the width | Screen density in dpi |
| `refresh` | the monitor's, at most `120` (more with a `phone` you chose that has it) | Display refresh rate in Hz |
| `gpu_ui` | `true` | Draw app screens on the GPU, as a phone does; `false` draws them on the CPU |
| `compile` | `true` | Compile an app's Java code once, after installing it |
| `phone` | `rog-phone-9-pro` | Phone the app believes it runs on, for games that offer high frame rates only on phones they know. `alr config com.example.game phone=alr` tells it the truth, "ALR Phone"; a wrong name lists the known ones, `MAKER/MODEL/DEVICE` makes your own. Some games forbid this. It does not get past Play Integrity |
| `rotate` | `true` | Turn the screen when the app asks for it |
| `gpu` | `true` | Draw with the computer's Vulkan driver |
| `audio` | `true` | Play sound |
| `microphone` | the desktop's | Microphone for apps you allow to record: a PipeWire source by name (`pactl list short sources`), or `off` for none |
| `network` | `true` | Let apps that declare `INTERNET` use the network |
| `memory` | `4096` | Memory for the app in MiB, 256 to 8192 |
| `translate` | `true` | Run ARM64-only apps through Tachyon |
| `gestures` | `true` | Swipe from the edges for back and home; `F1` switches it and remembers it for the app |
| `mangohud` | `false` | Start with the frame rate overlay shown, when MangoHud is installed; `F1` switches it and remembers it for the app |
| `log_hud` | `false` | Start with the app's log shown over its picture, as `F3` does |
| `google` | `true` | Google sign-in and services, through microG, for apps made for them |
| `microg` | | Path of the microG Services APK, for apps that need Google services |
| `microg_sha256` | | SHA-256 of that file |

The command line wins over `ALR_*` environment variables, those over the app's section, and that over
`[default]`. Debugging switches are only variables. A line such as `ALR_FPS_LOG = 1` sets one
from the file.

### Permissions

An app starts without microphone, location, contacts, media, notification and similar access. When it asks for the
microphone, notifications or media, ALR asks you and remembers a yes. For anything else, and when there is no window to ask in, it is told no.
Its shared storage is a folder of its own, never your files. You can also decide beforehand:

```sh
alr permissions org.example.app
alr grant org.example.app android.permission.POST_NOTIFICATIONS
```

### Files, links and notifications

Apps reach the rest of your desktop only through you:

| The app wants to | What happens |
|---|---|
| Open or attach a file | Your desktop's file dialog. The app gets the file you pick and never sees the path or its neighbours |
| Save a file as | The same dialog. Edits to a document you opened go back to that file |
| Open a link or write a mail | ALR asks, then opens your browser or mail program |
| Share a file or text | ALR asks, then puts it in your downloads folder or on your clipboard |
| Notify you | A desktop notification, once `POST_NOTIFICATIONS` is granted. Clicking it opens the right place |

The app forgets picked files when it closes. An app's own clipboard is separate from the desktop's.
This uses `zenity` or `kdialog`, `xdg-utils`, `wl-clipboard` and `libnotify`. Without one of them, only that part is missing.

## When something breaks

| | |
|---|---|
| Nothing starts | `alr doctor` checks user namespaces, Wayland, the GPU and the Android image |
| An app closes or stays blank | `alr logs <app> -n 200` shows the end of its last run, in Android's own log |
| Pictures are wrong or missing | `alr config <app> gpu=false` draws without the GPU. Slow, but it shows where the fault is |
| A big game is killed | `alr config <app> memory=8192` |
| It waits for another app | One runs at a time. Close the other window, or `alr stop <app>` |

Lines with `unhandled` name system calls ALR does not answer yet. They are the best thing to put in a bug report.
Remove account names and tokens first.

## How it works

![Five layers: your app, Android 16, ART and Bionic, ALR, Linux](assets/layers.webp)

| Part | |
|---|---|
| `alr/manager` | The `alr` command: registry, sandbox, settings, window, controls, sound, F-Droid, package desk |
| `alr/apk` | APK reader: ZIP, binary XML, resources, DEX, ELF, signatures |
| `alr/platform` | Android's side: a system server made of small stand-ins, and native helpers |
| `alr/tachyon` | ARM64 to x86-64 translator, loaded by ART as a native bridge |
| `alr/bridges/graphics/vk` | Carries Vulkan calls from the app to the computer's driver |

- **The framework is Android's own.** Activities, views, fonts, WebView and codecs are the real code. ALR answers the
  calls that would go to Android's system services, by method name. An unknown call gets a neutral answer and a
  line in the log.
- **OpenGL ES** goes through Android's ANGLE to Vulkan. **Vulkan** calls travel over a socket to a helper
  outside the sandbox, one for each app process. Buffers are shared memory, not copies.
- **Tachyon** compiles ARM64 code to x86-64 as it is reached. Only the app's own libraries are translated.
  Bionic, ART, codecs and graphics run natively.

### Isolation

Apps run without privileges in their own user, mount, process and IPC namespaces, with a memory limit.
Your home directory is not there. An app with network access shares the computer's network, including
services on localhost.

This keeps ordinary apps tidy. **It is not a boundary against hostile ones:** the Vulkan helper passes an app's
calls to your GPU driver as your user. Only run apps you would also run on your phone.

## Limits

- **One app at a time.** Opening another app closes the first.
- **No 32-bit code.** Apps that only ship `armeabi-v7a` or `x86` cannot be installed.
- **No camera, Bluetooth, sensors or location.**
- **No background life.** Alarms, jobs and notifications work while the app is open, and end with it.
- **Firefox** and possibly other browsers with their own engine crash while starting.
- **Media:** no video recording, subtitles or protected (DRM) video.
- **YouTube** stops after about 40 seconds. microG gets a playback token, but Google's servers do not accept it.
- **Play Integrity and anti-cheat.** ALR does not pretend to be a certified phone. Apps that insist on one refuse to run,
  and online games may ban accounts.
- **Wayland and x86-64** are what it is developed on. ARM64 computers are untested.

## To do

Planned, not built yet, in no fixed order:

- [ ] **Simple setup and install**, in the style of `pacman`: one short command to install ALR and keep it up to date
- [ ] **Flatpak and other package managers**
- [ ] **A proper graphical app** to install and manage all your Android apps
- [ ] **A configurator as a window**: `alr settings` shows and changes every setting in the terminal; the same with a mouse is still missing
- [ ] **Phone model emulation, the rest**: the `phone` setting names a phone; games that go by the graphics chip still see the real one
- [ ] **More speed**
- [ ] **A game mode**, only for games
- [ ] **Sensors a PC does not have**, such as a gyroscope, through hardware that does

## Development

```sh
cd alr && cargo test --workspace                   # Rust side
scripts/build-java-helpers.sh                      # after changing alr/platform/bootstrap/java
scripts/build-tachyon.sh                           # after changing alr/tachyon
```

### The site

`site/` is a plain web page without a build step (`three.min.js` is three.js 0.188, bundled with only what the page uses). A push to `main` puts it online. To look at it: `python3 -m http.server -d site`.

### Checking apps

`scripts/fetch-apks.sh` downloads a fixed set of open-source apps. `scripts/corpus.py` starts each one and checks
that it launches, draws and stays alive, then compares with the last run.

Notes on performance work, reviews and open gaps are in [`plan/`](plan).

## Licence

Apache-2.0, see [LICENSE](LICENSE). Android, Google Play, YouTube, F-Droid, Zenless Zone Zero and the apps
pictured belong to their owners.
ALR is not affiliated with any of them.
