# ALR

**Android apps on Linux.** No phone, no emulator, no virtual machine.

ALR runs unmodified APKs as ordinary Linux processes. The app gets Android 16's own ART, Bionic and
framework code. Everything a phone would add around them (window, GPU, sound, input, network,
Google services) is connected to the Linux desktop.

```text
 APK ───●──────────●──────────────●─────────────●──────────────●─── window
     verify     install     Android 16      Vulkan, sound,   Wayland
     signature  registry    ART + framework input, network
                                 │
                                 └── Tachyon: ARM64 code on x86-64
```

## What runs

| | |
|---|---|
| **F-Droid** | The official client. Browse, search, download, install and open apps from it |
| **YouTube** | Home, search, video with sound, rotation, full screen. Google ends playback after about 40 s, see [Limits](#limits) |
| **Zenless Zone Zero** | ARM64-only Unity game: login, open world, 30 fps (its own cap) at 1080p on a GTX 1060 |
| **Torch Client** | ARM64-only native Vulkan game |
| **Apps from F-Droid** | These start and work at a first look: Aegis, AntennaPod, Aurora Store, Breezy Weather, DAVx⁵, KeePassDX, KOReader, Markor, Organic Maps, Termux, Tusky, VLC |
| **Games from F-Droid** | The same: Luanti, Mindustry, Shattered Pixel Dungeon, Unciv |

## Set up

An x86-64 Linux desktop with Wayland and a Vulkan driver. You need Rust with `rust-src`, GCC, a JDK,
Python 3, `curl`, `e2fsprogs` and the Vulkan headers and loader. On Arch:

```sh
sudo pacman -S --needed rust rust-src gcc jdk-openjdk python curl e2fsprogs vulkan-headers vulkan-icd-loader
```

Then one script. It downloads Google's public Android 16 system image and builds ALR against it. It
does not need root, and everything it makes is in `~/.cache/alr` and `alr/target`.

```sh
git clone https://github.com/toeeshchaudhary/alr.git && cd alr
scripts/setup.sh
export PATH="$PWD/alr/target/release:$PATH"
```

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

### Apps from F-Droid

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
| `Esc` | back |
| `F1` | edit on-screen controls: bind keys, mouse and gamepad to places on the screen |
| `F2` | controls on or off |
| `Right Shift` + `F12` | frame rate overlay (after `scripts/fetch-mangohud.sh`) |

## Settings

`alr config` shows every setting, its value and where that value comes from.

```sh
alr config memory=6144                             # for all apps
alr config com.example.game size=1920x1080         # for one app
alr config com.example.game size=                  # back to normal
```

They are kept in `~/.config/alr/config.toml`, which you can also edit:

```toml
[default]
memory = 6144

["com.example.game"]
size = "1920x1080"
mangohud = false
```

| Setting | Built in | |
|---|---|---|
| `size` | phone | Screen in pixels. Empty: 720x1600, turned the way the app wants |
| `density` | from the width | Screen density in dpi |
| `refresh` | `60` | Display refresh rate in Hz |
| `rotate` | `true` | Turn the screen when the app asks for it |
| `gpu` | `true` | Draw with the computer's Vulkan driver |
| `audio` | `true` | Play sound |
| `network` | `true` | Let apps that declare `INTERNET` use the network |
| `memory` | `4096` | Memory for the app in MiB, 256 to 8192 |
| `translate` | `true` | Run ARM64-only apps through Tachyon |
| `mangohud` | `true` | Frame rate overlay, when MangoHud is installed |
| `microg` | | Path of the microG Services APK, for apps that need Google services |
| `microg_sha256` | | SHA-256 of that file |

The command line wins over `ALR_*` environment variables, those over the app's section, and that over
`[default]`. Debugging switches are only variables. A line such as `ALR_FPS_LOG = 1` sets one
from the file.

### Permissions

An app starts without location, contacts, media, notification and similar access. When it asks for notifications
or media, ALR asks you and remembers a yes. For anything else, and when there is no window to ask in, it is told no.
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

### Google services

ALR contains no Google code. Apps that need Google Play services can use
[microG](https://microg.org), which runs unmodified in processes of its own:

```sh
alr config microg=/path/to/com.google.android.gms.apk microg_sha256=$(sha256sum /path/to/com.google.android.gms.apk | cut -d' ' -f1)
```

## How it works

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
- **No camera, microphone, Bluetooth, sensors or location.**
- **No background life.** Alarms, jobs and notifications work while the app is open, and end with it.
- **Media:** no recording, subtitles or protected (DRM) video.
- **YouTube** stops after about 40 seconds. microG gets a playback token, but Google's servers do not accept it.
- **Play Integrity and anti-cheat.** ALR does not pretend to be a certified phone. Apps that insist on one refuse to run,
  and online games may ban accounts.
- **Wayland and x86-64** are what it is developed on. ARM64 computers are untested.

## Development

```sh
cd alr && cargo test --workspace                   # Rust side
scripts/build-java-helpers.sh                      # after changing alr/platform/bootstrap/java
scripts/build-tachyon.sh                           # after changing alr/tachyon
```

### Checking apps

`scripts/fetch-apks.sh` downloads a fixed set of open-source apps. `scripts/corpus.py` starts each one and checks
that it launches, draws and stays alive, then compares with the last run.

After a run, Android's log is in `~/.cache/alr/android16/sysroot/data/fw-logs.txt`. Lines with `unhandled` name the system
calls an app made that ALR does not answer yet, which is the first place to look when an app misbehaves.

Notes on performance work, reviews and open gaps are in [`plan/`](plan).

## Licence

Apache-2.0, see [LICENSE](LICENSE). Android, F-Droid, YouTube and Zenless Zone Zero belong to their owners.
ALR is not affiliated with any of them.
