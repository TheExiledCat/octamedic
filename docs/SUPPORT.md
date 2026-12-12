# Support

Fixes for things people run into, by system, then the ones that are the same everywhere. If yours
isn't here, see [Reporting a problem](#reporting-a-problem) at the end.

- [Windows](#windows)
- [macOS](#macos)
- [Linux](#linux)
- [On every system](#on-every-system)
- [Where OctaMEDIC keeps its files](#where-octamedic-keeps-its-files)
- [Reporting a problem](#reporting-a-problem)

## Windows

### "Windows protected your PC"

OctaMEDIC isn't signed with a code signing certificate, so SmartScreen warns about it the first
time. Click **More info**, then **Run anyway**. It only asks once per download.

If there's no **Run anyway**, your PC's policy (often a work or school PC) blocks unsigned apps.
Right-click the zip *before* unzipping it, choose **Properties**, tick **Unblock** at the bottom and
click **OK**, then unzip it again. If it's still blocked, ask whoever manages the PC.

### My antivirus says it's a virus, or deletes it

Unsigned programs that nobody has downloaded much yet sometimes get flagged by mistake. The release
zips are built from the source on GitHub by the
[release workflow](https://github.com/TheExiledCat/octamedic/actions/workflows/release.yml), so you
can check the build that made yours. To run it anyway, restore it from your antivirus' quarantine
and add the folder as an exception (in Windows Security: **Virus & threat protection > Manage
settings > Exclusions**). You can also [build it yourself](../README.md#building-from-source).

### "VCRUNTIME140.dll was not found" or "MSVCP140.dll is missing"

The Windows builds need Microsoft's Visual C++ runtime, which most PCs already have. Install the
latest **Visual C++ Redistributable** from
[Microsoft](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist): `X64` for most
PCs, `ARM64` for Windows on ARM.

### The window stays white, or opens and closes straight away

Usually the graphics driver doesn't get on with the graphics backend OctaMEDIC picked. Try another
one: open a Command Prompt in the folder you unzipped (type `cmd` in Explorer's address bar and
press Enter) and run

```bat
set OCTAMEDIC_GRAPHICS=dx12
octamedic_gui.exe
```

If that doesn't help, try `vulkan`, then `gl`. When one works, put it in `config.toml`
so it's used every time:

```toml
graphics = "dx12"
```

([CONFIG.md](CONFIG.md#graphics) has the details.) It's also worth updating your graphics driver
from NVIDIA, AMD or Intel's site, and trying with overlays turned off (Steam, Discord, OBS,
RivaTuner/MSI Afterburner, GeForce Experience). Remote Desktop and virtual machines often don't
have the graphics support it needs.

#### Older graphics cards

If OctaMEDIC won't open, or closes straight away, on older Intel graphics, an old ThinkPad or a
Mac from before 2012, switch to the software renderer. It draws the screen without using the
graphics card, so it works on machines the normal way can't.

The easiest way is `octamedic-configurer`, which is in the same folder as the app and works even
when the app won't open. Open it, pick **Graphics**, choose **Software**, press `S` to save, then
start OctaMEDIC from the same screen ([CONFIG.md](CONFIG.md) says more about it).

Or add this line to `config.toml` ([CONFIG.md](CONFIG.md#graphics) says where it is):

```toml
graphics = "software"
```

Or try it once without editing anything. On Windows, from a Command Prompt in the folder you
unzipped:

```bat
set OCTAMEDIC_GRAPHICS=software
octamedic_gui.exe
```

On macOS or Linux, from a terminal:

```sh
OCTAMEDIC_GRAPHICS=software ./octamedic_gui
```

You can tell it's on because the window title ends in "software". It's slower than the normal way,
and the screen filters are worked out by the processor, so on an old machine they can make it
choppy. Turn them off if it does.

Please add your `crash.log` and graphics card to
[issue #53](https://github.com/TheExiledCat/octamedic/issues/53), so it can be fixed for everyone.

### It closes with no message and no crash log

A few kinds of crash end the program before it can write anything:

- **To see a stack overflow or other last words**, run it from a Command Prompt with its errors
  going to a file, then attach `err.txt` to your report:

  ```bat
  octamedic_gui.exe 2> err.txt
  ```

- **For a crash in a driver**, open **Event Viewer**, go to **Windows Logs > Application**, and
  look for an **Application Error** for `octamedic_gui.exe` at the time it closed. Its **Faulting
  module name** says what crashed: a name like `nvoglv64.dll` or `nvwgf2umx.dll` (NVIDIA),
  `atiumd64.dll` or `amdxx64.dll` (AMD), or `igd…` (Intel) is the graphics driver, and the
  backend tip above is worth trying.

### Which zip do I need?

`x86_64-pc-windows-msvc` for almost every PC. `aarch64-pc-windows-msvc` is only for Windows on ARM
(Snapdragon laptops, Surface Pro X). To check, open **Settings > System > About**: **System type**
says x64 or ARM-based.

## macOS

### "OctaMEDIC can't be opened" or "Apple could not verify…"

OctaMEDIC isn't notarized by Apple, which needs a paid developer account, so Gatekeeper stops it
the first time. To open it anyway:

1. Try to open it once, and click **Done** (or **OK**) on the warning.
2. Open **System Settings > Privacy & Security** and scroll down to **Security**. There's a line
   saying OctaMEDIC was blocked: click **Open Anyway** and confirm with your password or Touch ID.
3. Open it again and click **Open**.

On macOS 14 and older, right-clicking the app and choosing **Open** also works. macOS 15 removed
that, so use the steps above.

Or do it in Terminal, which also works when the button doesn't show up:

```sh
xattr -dr com.apple.quarantine /Applications/OctaMEDIC.app
```

### "OctaMEDIC is damaged and can't be opened. You should move it to the Trash"

It isn't damaged; macOS says this about some downloaded apps that aren't notarized. Run the
`xattr` command above, then open it again. If it still says so, download the zip again with Safari
and unzip it with Finder (double-click it), since some other unzip tools leave the app's signature
broken.

### The command line tool won't run

`mmd_cli` needs the same, once, in the folder you unzipped it to:

```sh
xattr -d com.apple.quarantine mmd_cli
chmod +x mmd_cli
./mmd_cli song.mmd1
```

### "You can't open the application because this Mac doesn't support it"

You have the wrong zip. `aarch64-apple-darwin` is for Apple Silicon (M1 and later), and
`x86_64-apple-darwin` for Intel Macs. **Apple menu > About This Mac** says which you have under
**Chip** (Apple M…) or **Processor** (Intel). The Intel build also runs on Apple Silicon through
Rosetta, but slower.

### Double-clicking a module doesn't open it

Not yet. Open it with LOAD SONG on the FILES panel, or from Terminal with OctaMEDIC closed:

```sh
open -a OctaMEDIC --args ~/Music/song.mmd1
```

Give the whole path, since the app doesn't start in the folder you're in.

### Which key is the Amiga key?

Cmd, or the right Option key. Cmd+Q quits, as usual.

## Linux

### "Permission denied" when running it

Some unzip tools don't keep the file executable:

```sh
chmod +x octamedic_gui
./octamedic_gui
```

### "error while loading shared libraries: libasound.so.2"

It needs ALSA's library, for sound. Install it with your package manager:

| Distro | Command |
|---|---|
| Debian, Ubuntu, Mint, Pop!_OS | `sudo apt install libasound2` (on Ubuntu 24.04 and later, `libasound2t64`) |
| Fedora | `sudo dnf install alsa-lib` |
| Arch, Manjaro | `sudo pacman -S alsa-lib` |
| openSUSE | `sudo zypper install libasound2` |

PipeWire and PulseAudio systems still need it: OctaMEDIC talks to them through ALSA.

### "version `GLIBC_2.xx' not found"

The Linux builds are made on Ubuntu 22.04, so they need glibc 2.35 or newer (Ubuntu 22.04,
Debian 12, Fedora 36 and later). On anything older,
[build it from source](../README.md#building-from-source).

### The window stays black or white, or doesn't open

Make sure your graphics drivers have Vulkan or OpenGL support (on Debian and Ubuntu, the
`mesa-vulkan-drivers` package for AMD and Intel, or NVIDIA's own driver), then try the other
backend:

```sh
OCTAMEDIC_GRAPHICS=gl ./octamedic_gui
OCTAMEDIC_GRAPHICS=vulkan ./octamedic_gui
```

On Wayland, if the window closes straight away, try it through XWayland:

```sh
WAYLAND_DISPLAY= ./octamedic_gui
```

### No message box when it crashes

The crash message uses `zenity` or `kdialog`. Without either installed, it's only written to
`crash.log`. Installing `zenity` gets you the message.

### In WSL

The GUI runs in WSL, but sound through WSL's audio is often crackly or distorted, and under WSLg's
Wayland the window closes straight away (run it with `WAYLAND_DISPLAY=` as above). The Windows
build works better on the same machine.

## On every system

### No sound

- If the notification bar says **NO AUDIO**, OctaMEDIC couldn't open a sound device. Check that one
  is plugged in and switched on, and that another program isn't holding it in exclusive mode
  (some DAWs and ASIO drivers do), then restart OctaMEDIC.
- Open VOL's **OUTPUT** and pick the device you're listening on. If the device you picked before
  is gone, OctaMEDIC uses the system's default and says so.
- Check the master volume and that the tracks aren't muted on the EDIT panel.

Ctrl+` opens the debug console, which lists everything that went wrong while starting up.

### No MIDI goes out, or my keyboard isn't heard

On the MIDI page, MIDI ACTIVE has to be on, and the ports are picked in CONFIG: INPUT also needs
its switch on to play from a keyboard. A saved port that isn't plugged in says so in a notification
and is kept for when it is. Start, continue and stop go out whenever MIDI is on, and SEND SYNC adds the clock. Nothing
follows a clock that comes in yet. What goes out and comes in shows in the debug console (Ctrl+`).

### My keyboard has no right Alt (the Amiga key)

The Windows key works as the Amiga key too, and Cmd on a Mac. On many European layouts the right
Alt is AltGr; if that doesn't act as the Amiga key, use the Windows key.

### A song I saved won't open in the real OctaMED

Songs are saved as MMD1 with their instruments, the format OctaMED Professional brought in, so
MED and the OctaMED versions before Professional can't read them. If OctaMED Pro v4 can't open it
either, that's a bug: please [report it](#reporting-a-problem) with the file.

### A module won't load

OctaMEDIC loads MMD0 and MMD1 modules, whatever the file is called: it goes by what's inside.
MMD2 and MMD3 (OctaMED Soundstudio), ProTracker and SoundTracker modules can't be loaded yet. If an
MMD0 or MMD1 module won't load, please report it with the file.

### My settings are gone, or a setting is broken

If `config.toml` can't be read, OctaMEDIC renames it to `config.toml.bak`, starts with the defaults
and says so in a notification. To start over on purpose, close OctaMEDIC and delete `config.toml`.
[CONFIG.md](CONFIG.md) has every setting.

### OctaMEDIC feels slow or choppy

Send `profile.txt` from the settings folder (see
[Where OctaMEDIC keeps its files](#where-octamedic-keeps-its-files)) with your report. OctaMEDIC
writes it when you quit, and it describes that session, so quit normally after the slow part. It
says how fast the screen ran and how long each frame took. If it isn't there, the profiler may be
turned off: [CONFIG.md](CONFIG.md#profiler) says how to turn it on. To watch the numbers live,
press Ctrl+Shift+F10: a small box in the bottom right corner shows, over about the last ten
seconds, the frame rate against the target (50 on PAL, 60 on NTSC), the 1% and 0.1% low (the
average rate of the slowest frames, which is what stutter shows up in), the time each frame took
and which part of it took longest, and how many frames were skipped (nothing changed), partly
redrawn, or late. A screenshot of it helps too. Frames that were skipped aren't a problem: they
mean the software renderer had nothing to redraw.

### My monitor stays at a low resolution after fullscreen

Fullscreen (Alt+Enter, or `fullscreen = true` in [CONFIG.md](CONFIG.md#fullscreen)) switches the
monitor to a low resolution and switches it back when you leave fullscreen or quit. If OctaMEDIC
crashes or is killed while it's fullscreen, the monitor may stay at the low resolution:

- On Linux with X11, run `xrandr --auto` in a terminal to put every monitor back to its preferred
  mode.
- On Windows the resolution comes back when the program ends. If it doesn't, right-click the
  desktop, open Display settings and pick your monitor's resolution again.
- On a Mac it comes back when the program ends.

A few more things about fullscreen:

- On Wayland there's no way to change the resolution, so fullscreen uses your desktop resolution
  and OctaMEDIC scales its picture up to it. Run it through XWayland
  (`WAYLAND_DISPLAY= ./octamedic_gui`) to get the low resolution.
- On a widescreen monitor the low resolution is 4:3 or close to it, and the monitor or graphics
  driver may stretch it across the whole screen. Look for a "maintain aspect ratio" (or
  "scaling: preserve aspect ratio") setting in the graphics driver's control panel or the
  monitor's menu to get black bars at the sides instead.
- Alt+Enter is the left Alt key only. The right Alt is the Amiga key, and Amiga+Enter does nothing.
- On Windows, Alt+Tab doesn't take OctaMEDIC out of fullscreen, and its window may stay on top of
  the other programs. Press Alt+Enter, or the Windows key, to get out of it. If that's a problem for
  you, please report it.
- On a Mac, the window's green button makes macOS's own fullscreen, which doesn't change the
  resolution and isn't what Alt (Option)+Enter and Ctrl+Cmd+F do. In the low resolution mode macOS
  hides the menu bar and the Dock, and Cmd+Tab doesn't switch programs.

### The screen looks blurry, curved or noisy

Those are the screen filters. Ctrl+F11 opens them, with **Toggle all** to switch them all off.

## Where OctaMEDIC keeps its files

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\octamedic` (paste it into Explorer's address bar) |
| macOS | `~/Library/Application Support/octamedic` (in Finder: **Go > Go to Folder…**) |
| Linux | `~/.config/octamedic` |

`config.toml` holds the settings, `profile.txt` how smoothly the last session ran, and `crash.log`
the last crash. When OctaMEDIC crashes, a message
says so and its **Open crash log** button (**Yes** on Windows) opens it.

## Reporting a problem

[Open an issue](https://github.com/TheExiledCat/octamedic/issues/new/choose) with the bug report
template, or ask on the Discord linked from the [README](../README.md). It helps to include:

- Your system and version (e.g. Windows 11 24H2, macOS 15.1, Ubuntu 24.04), and which zip you
  downloaded
- What you did, what happened, and what you expected (or what the real OctaMED does)
- `crash.log`, if there is one, or the output from the tips above if there isn't
- Your graphics card, for anything to do with the window
- The module, if it's about a song (please no copyrighted samples)
