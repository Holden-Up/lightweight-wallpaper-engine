# Lightweight Wallpaper Engine (LWE)

A live desktop wallpaper for Windows with widgets: a clock, a "Now Playing" music card, a music visualizer, PC stats, an app launcher, and custom widgets you can write yourself. It is built to stay out of your way. When nothing on screen changes, it uses almost no CPU, GPU or memory. It stops drawing completely while a window covers the desktop, while the PC is locked, or while the screen is off.

- [Part 1 – Getting started](#part-1--getting-started)
- [Part 2 – Customizing your desktop](#part-2--customizing-your-desktop)
- [Part 3 – For technical users](#part-3--for-technical-users)

---

## Part 1 – Getting started

### What you need

- Windows 10 or Windows 11 (64-bit).

### Install

1. Download **`lwe-setup-<version>.exe`** from the [latest release](https://github.com/Holden-Up/lightweight-wallpaper-engine/releases/latest).
2. Double-click it.
   - If Windows shows a blue box saying *"Windows protected your PC"*, click **More info**, then **Run anyway**. This appears because the app isn't digitally signed.
3. Click **Yes** to install.
4. The wallpaper starts right away, behind your desktop icons, with a clock in the middle of the screen. The installer offers to open Settings.

The installer needs no admin rights: it installs for your user only, in `%LOCALAPPDATA%\Programs\Lightweight Wallpaper Engine`. It adds two Start menu entries: **Lightweight Wallpaper Engine** (starts the wallpaper) and **Lightweight Wallpaper Engine Settings**.

To update, download a newer installer and run it. Your settings are kept.

### Find the tray icon

LWE has no window of its own. It lives in the system tray, at the bottom-right of the taskbar, next to the clock.

- If you can't see the **LWE** icon, click the small **^** arrow to show hidden icons.
- To keep the icon visible, drag it from that pop-up onto the taskbar.

Click the icon to open **Settings**. Right-click it for the menu:

| Menu item  | What it does                                                    |
| ---------- | --------------------------------------------------------------- |
| Settings…  | Opens the settings window.                                       |
| Pause      | Freezes the wallpaper. Choose **Resume** to start it again.      |
| Quit       | Closes LWE. Your normal Windows wallpaper comes back.             |

### Start automatically with Windows

1. Open **Settings**, then go to the **General** tab.
2. Tick **Start Lightweight Wallpaper Engine when I sign in**.

### Uninstall

1. Open Windows **Settings → Apps → Installed apps**.
2. Find **Lightweight Wallpaper Engine**, click **⋯**, then **Uninstall**.
3. You're asked whether to also delete your settings and custom widgets. Choose **No** to keep them for a later reinstall.

---

## Part 2 – Customizing your desktop

Open **Settings** from the tray icon. **Every change is applied to the desktop immediately**; there is no Save button. The top bar shows:

- **✓ Saved — applied live**: your change is already on the desktop.
- **↺ Revert**: undoes every change made since you opened the window.
- **● Engine not running**: the wallpaper is closed. Click **Start engine** to start it.

### Choose a monitor

On the left is a map of your screens. Click a screen to choose which one you're editing.

- **Default**: the settings every monitor uses unless you customize it.
- To give one monitor its own look, select it and click **Customize this monitor**.
- **Use defaults instead** removes that monitor's own settings again.

### Background tab

Pick a **Type**:

| Type              | What you get                                                                          |
| ----------------- | ------------------------------------------------------------------------------------- |
| Windows wallpaper | Keeps your current Windows wallpaper; the widgets float on top of it.                  |
| Color             | One solid colour.                                                                     |
| Gradient          | A blend between two colours, in the direction you choose.                              |
| Image             | Any picture. Click **Browse…** to pick it.                                            |
| Slideshow         | Every picture in a folder, changed on a timer, either in order or shuffled.            |

For images and slideshows, **Fit** controls how the picture fills the screen: Fill, Fit, Stretch, Center or Tile.

The preview above the options shows the result as it will look on the selected monitor. For a slideshow it shows the first picture in the folder.

To use one background on every screen, go to **General** and tick **Same background on all monitors**. Widgets stay separate per monitor either way.

### Widgets tab

1. Add a widget with the buttons at the top: **+ Clock**, **+ Now Playing**, **+ Visualizer**, **+ PC stats**, **+ App launcher** or **+ Custom ▾**.
2. **Move and resize** a widget by dragging it, or its edges, in the preview. The preview shows your real background, including your own Windows wallpaper, so you can place widgets on exactly the part of the picture you want. The real desktop follows as you drag.
3. Or use **Position & size** under the widget list:
   - **Anchor** is the screen corner, edge or centre the widget sticks to.
   - The X, Y, width and height values are shares of the screen.
4. The selected widget's own options appear on the right.
5. Each row in the widget list has buttons:
   - **▲ ▼** change which widgets draw in front.
   - **⧉** duplicates the widget.
   - **🗑** deletes it.

Helpers above the preview:
- **Rulers**.
- **Smart guides**: snap to screen edges, the centre and other widgets.
- **Grid**: snap to a grid.

#### The widgets

- **Clock**:
  - 12 or 24-hour time, with or without seconds.
  - Date in several formats.
  - Font, weight, colour, opacity and shadow.
  - A **time zone** (for a world clock) and an optional **label**, such as "Tokyo".
- **Now Playing**:
  - Shows what's playing in Spotify, your web browser or any app that shows up in Windows' own media controls.
  - Shows the song title, artist, which app is playing, a progress bar with times, and album art.
  - Has play/pause, previous and next buttons.
  - Hides itself when nothing is playing.
  - Set **Preferred app** to always follow one app, such as Spotify.
- **Visualizer**:
  - Moves with the music.
  - Four styles: spectrum bars, waveform, circular ring and pulse.
  - Adjustable bar count, smoothing, sensitivity and thickness.
  - Colours can be a single colour, a gradient, or **match the album art**.
  - It listens to the app shown in Now Playing, or to all sound when there isn't one.
  - It stops completely during silence.
- **PC stats**:
  - Shows CPU, memory, disk space, disk activity (read / write) and network (download / upload).
  - Show or hide each one with the **Show** checkboxes.
  - Choose the **drive**, how often it updates (every 2 seconds by default), the font and the colours.
  - It reads nothing while the widget is hidden behind a window or the PC is locked.
- **App launcher**:
  - A grid of app icons. Clicking an icon opens that app **on that screen**.
  - **Add installed apps** lists everything installed on your PC.
  - **Browse .exe / shortcut…** lets you pick any program or shortcut.
  - Labels and columns are optional.

- **Custom widgets** (**+ Custom ▾**): small programs anyone can write (see [Writing a custom widget](#writing-a-custom-widget)). Three come with LWE:
  - **Analog clock**: a clock face with hands.
  - **Focus timer**: a countdown ring. Click it on the desktop to start or pause; click when done to reset.
  - **Audio orb**: a ring of bars that moves with the music, with the song title in the middle.

  Each custom widget has its own settings, such as colours and sizes, on the right. **Reset to defaults** undoes your changes.

#### Adding custom widgets from others

A custom widget is a folder containing `widget.toml` and `widget.luau`.

1. In the Widgets tab, click **+ Custom ▾ → Open my widgets folder**.
2. Copy the widget's folder into it.
3. It appears in the **+ Custom ▾** menu within a few seconds.

Custom widgets can't read or change your files, use the internet or start programs. They can only draw on the wallpaper.

> **Clicking widgets on the desktop:** the launcher, the Now Playing buttons and clickable custom widgets respond when the desktop is showing, for example after `Win + D`. A desktop icon sitting on top of a widget takes the click instead.

### Profiles tab

A profile keeps your backgrounds, widgets and performance settings under a name, so you can switch between several setups.

- **Save as profile** stores the current setup under the name you type.
- **Use** switches to a profile. If your current setup isn't saved anywhere, you're asked first.
- **Update** replaces what a profile holds with the current setup. Profiles don't change by themselves while you edit.
- **Rename**, **Copy** and **Delete** do what they say. Deleting a profile doesn't change your desktop.

**Moving a setup to another PC, or sharing it:**

1. Click **Export…** next to the profile and save the file.
2. On the other PC, click **Import a profile…** and choose that file.
3. Check the list of app shortcuts and tick the ones you trust. Clicking a shortcut on the desktop runs the program shown under its name, so only tick what you recognize.
4. Click **Add to my profiles**, then **Use**.

Good to know:
- The file holds settings only. Copy background pictures and custom widgets to the other PC yourself; the import tells you which ones are missing.
- The file contains the full paths of your pictures and apps, which can include your Windows user name.
- "Start with Windows" and the rulers/grid options stay as they are on each PC.
- Layouts made for specific monitors go to the monitors of the new PC, by name first and then in order. Any left over appear under **Not connected** on the left; **Use on…** gives one to a monitor you pick.

### Performance tab

| Setting              | What it means                                                                               |
| -------------------- | ------------------------------------------------------------------------------------------- |
| Max frame rate       | The most frames per second for moving content, such as the visualizer.                      |
| On battery           | A lower frame rate to use on battery power.                                                  |
| Pause when covered   | Stop drawing a screen while windows cover it. Leave this on.                                 |
| Covered means        | How much of a screen must be covered before it pauses. 95% is the default.                   |
| Battery              | Pause everything while running on battery.                                                   |

The clock redraws only once a second, or once a minute when seconds are hidden. The visualizer runs only while sound is playing.

### Something went wrong?

| Problem                                       | Try this                                                                                                                                        |
| --------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| No tray icon                                  | Check the hidden icons (**^**). If it isn't there, LWE isn't running: start **Lightweight Wallpaper Engine** from the Start menu.                |
| Settings says "Engine not running"            | Click **Start engine**.                                                                                                                           |
| Settings says "config.toml has errors"        | The settings file was edited by hand and has a mistake. Fix it with **Open config.toml**, or click **Replace it with these settings**.             |
| Now Playing stays empty                       | The app must show up in Windows' media controls, the pop-up that appears when you press a media key. Most music apps and browsers do.              |
| A launcher icon doesn't open anything         | Show the desktop first (`Win + D`), then click the icon. Make sure no desktop icon sits on top of it.                                            |
| A custom widget shows a red box               | The widget's script has a mistake, and the box says what it is. Fix the script, or remove the widget. Saved fixes show up immediately.                |
| I want everything back to how it was          | **General → Reset everything to defaults**.                                                                                                       |

---

## Part 3 – For technical users

### How it is put together

The project is a Rust workspace with four crates:

| Crate                  | Output                       | Role                                                                                                     |
| ---------------------- | ---------------------------- | -------------------------------------------------------------------------------------------------------- |
| `crates/lwe`           | `lightweight-wallpaper.exe`  | The engine: desktop host window, rendering, media/audio, input, tray.                                    |
| `crates/lwe-settings`  | `lwe-settings.exe`           | The settings GUI (egui/eframe). It only edits `config.toml`.                                             |
| `crates/lwe-common`    | library                      | The config schema, the Luau widget runtime (`script.rs`, `lua.rs`) and pure, unit-tested logic (layout geometry, clock, DSP, pause rules, Win32 helpers). |
| `crates/lwe-setup`     | `lwe-setup.exe`              | The installer and uninstaller. It embeds the two programs and the example widgets, compressed.                          |

The example custom widgets live in `widgets/`.

The engine and the GUI talk **only through `config.toml`**. The GUI writes the file atomically (temp file, then rename). The engine watches the folder and reloads within about 60 ms, so edits made by hand apply live too. The engine ignores the `[editor]` section.

**Engine internals, in short:**

- **Desktop host.** A window is placed behind the desktop icons (WorkerW/Progman, including the Windows 11 24H2 layout). Each monitor has its own DirectComposition tree:
  - a base swapchain for the background and static widgets;
  - an optional animation layer, used only by visualizers and audio-driven custom widgets.
- **Drawing.** Direct2D and DirectWrite on D3D11, with WIC for images.
- **Scheduling, which is what keeps it idle:**
  - A blocking `GetMessageW` loop; there is no render loop.
  - Each monitor computes when it next needs a redraw (`next_due`), and a single timer wakes the engine for the earliest one.
  - A monitor is paused when windows cover it (union of window rects, driven by WinEvent and shell hooks), when the session is locked, when the display is off, or on battery if configured.
- **Media.** The WinRT `GlobalSystemMediaTransportControlsSessionManager` runs on its own MTA thread, started lazily the first time a Now Playing widget or visualizer needs it.
- **Audio.** Per-process WASAPI loopback for the Now Playing app, falling back to system loopback. FFT via `realfft`. The capture thread exists only while a visible visualizer needs it.
- **PC stats.** `GetSystemTimes`, `GlobalMemoryStatusEx`, `GetDiskFreeSpaceExW`, `IOCTL_DISK_PERFORMANCE` and `GetIfTable2`, read on a timer that exists only while a visible widget shows them. A read that changes nothing on screen draws nothing. No admin rights needed.
- **Input.** Raw input with `RIDEV_INPUTSINK`, registered only while the desktop is in the foreground. UI Automation detects whether a desktop icon is under the cursor.
- **Launching.** `ShellExecuteExW` with the target monitor, then the new app's window is moved onto that monitor.

### Configuration file

Location: `%APPDATA%\lightweight-wallpaper\config.toml`. The Settings app's **General → Config file** has **Open folder** and **Open in Notepad** buttons.

- Positions and sizes are **fractions of the monitor** (0.5 = half), so layouts survive resolution and DPI changes.
- Colours are `"#rrggbb"` or `"#rrggbbaa"`.
- Out-of-range values are clamped when loaded.
- If the file doesn't parse, the engine keeps the last good layout, and the Settings app refuses to overwrite the file until you fix it or choose to replace it.

```toml
version = 1

[general]
start_with_windows = true
same_background_for_all = false   # use [default].background everywhere

[performance]
max_fps = 60            # 1–240
battery_fps = 30        # 1–240
pause_when_covered = true
cover_threshold = 0.95  # 0.5–1.0 of the monitor hidden = "covered"
pause_on_battery = false

[editor]                # settings-window only
show_rulers = true
smart_guides = true
grid = false
grid_size = 0.05

# Used by every monitor without its own section.
[default.background]
kind = "gradient"       # overlay | color | gradient | image | slideshow
from = "#1b1f33"
to = "#0b0c12"
angle = 180             # CSS convention: 180 = top→bottom, 90 = left→right

[[default.widgets]]
kind = "clock"
hour24 = true
show_seconds = true
show_date = true
date_format = "long"    # long | short | iso | day-month-year | month-day-year
font = "Segoe UI Variable Display"
weight = 300            # 100–900
color = "#eef0f6"
opacity = 1.0
shadow = true
time_zone = "Tokyo Standard Time"   # Windows time-zone key; omit for local time
label = "Tokyo"

[default.widgets.placement]
anchor = "center"       # top-left | top | top-right | left | center | right | bottom-left | bottom | bottom-right
x = 0.0                 # offset from the anchor, fraction of monitor width  (-1..1)
y = -0.06               # offset from the anchor, fraction of monitor height (-1..1)
width = 0.8             # 0.02–1
height = 0.3            # 0.02–1

# A monitor with its own layout. The key is the monitor's hardware device path;
# the easiest way to create this section is "Customize this monitor" in Settings.
[monitors.'\\?\DISPLAY#...'.background]
kind = "image"
path = 'C:\Pictures\wall.jpg'
fit = "fill"            # fill | fit | stretch | center | tile
```

**Placement.** The widget's box is first aligned to the monitor at its anchor, then shifted by `x` and `y`:
- a `top-left` box sits in the top-left corner;
- a `center` box sits in the middle.

**Other background kinds:**
- `color` takes `color`.
- `slideshow` takes `folder`, `interval_secs` (5 s to 7 days, default 300), `shuffle` and `fit`.
- `overlay` takes nothing; it is transparent over the Windows wallpaper.

**Other widget kinds** (every field is optional; defaults are in `crates/lwe-common/src/config.rs`):

| `kind`         | Fields                                                                                                                                                                           |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `now-playing`  | `show_art`, `show_progress`, `show_controls`, `show_source`, `preferred_app` (e.g. `"Spotify"`), `font`, `color`, `accent`, `opacity`, `shadow`, `card`, `card_color`              |
| `visualizer`   | `style` (`bars`/`wave`/`ring`/`pulse`), `bars` (4–128), `mirror`, `smoothing` (0–0.95), `sensitivity` (0.2–4), `thickness` (0.1–1), `rounded`, `color_mode` (`solid`/`gradient`/`album-art`), `color`, `color2`, `opacity` |
| `pc-stats`     | `show_cpu`, `show_memory`, `show_disk_space`, `show_disk_activity`, `show_network`, `drive` (e.g. `"C:"`), `update_secs` (1–60), `show_bars`, `font`, `color`, `accent`, `opacity`, `shadow`, `card`, `card_color` |
| `launcher`     | `items = [{ name = "...", target = "..." }]`, `show_labels`, `columns` (0 = auto), `label_color`, `card`, `card_color`                                                            |
| `script`       | `widget` (the custom widget's folder name, e.g. `"analog-clock"`) and a `[...settings]` table with values for the settings its `widget.toml` declares                              |

A launcher `target` can be:
- an `.exe` path;
- a `.lnk` shortcut;
- an installed app as `shell:AppsFolder\<AppUserModelID>`.

**Profiles** are `%APPDATA%\lightweight-wallpaper\profiles\<name>.toml`, in the same format as `config.toml` but without `[editor]` and `start_with_windows`. The engine never reads them: switching copies one into `config.toml`. Importing treats the file as untrusted (`lwe-common/src/profile.rs`): at most 1 MB, network paths and unusual launch targets are removed, and every launcher entry needs the user's approval.

### Command-line options

| Command                                                         | Effect                                                                                                   |
| --------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| `lightweight-wallpaper.exe`                                     | Start. If an instance is already running, it is replaced.                                               |
| `lightweight-wallpaper.exe --quit`                              | Ask the running instance to exit.                                                                        |
| `lightweight-wallpaper.exe --render-test [dir]`                 | Render sample layouts to PNG files in `dir` (default `render-test`) and run layout checks. Exits 1 on failure. |
| `lwe-settings.exe --tab widgets --monitor 0 --widget 2`          | Open on a given tab (`background`/`widgets`/`profiles`/`performance`/`general`), monitor (`default` or index) and widget. |

| `lwe-settings.exe --warm-up`                                    | Used by the installer: let the graphics driver prepare, without showing a window, then exit.             |
| `lwe-setup.exe [--silent] [--dir <folder>] [--no-launch]`       | Install. `--silent` asks nothing and reports errors through the exit code.                               |
| `lwe-setup.exe --uninstall [--silent] [--purge]`                | Uninstall. With `--silent`, `--purge` also deletes the settings and custom widgets.                      |

Set `LWE_TRACE_DRAWS=1` to log every frame the engine draws. Use it to confirm that nothing redraws when it shouldn't. Logs go to stderr, and only a **debug** build has a console; release builds are windowless.

Set `LWE_WIDGETS_DIR` to a folder of custom widgets to load them ahead of the installed ones, which is handy while developing.

### Building from source

You can build on Windows directly, or cross-compile from Linux/WSL. Both produce the same programs and installer.

#### On Windows (MSVC)

1. Install [Rust](https://rustup.rs) and Visual Studio or the **Build Tools for Visual Studio**, with the **Desktop development with C++** workload. Luau is C++, so a C++ compiler is needed.
2. In the repo folder:

```powershell
cargo build --release --target x86_64-pc-windows-msvc        # the two programs
cargo test --workspace --target x86_64-pc-windows-msvc
powershell -ExecutionPolicy Bypass -File tools\package.ps1     # → dist\lwe-setup-<version>.exe
```

`--target` is needed because `.cargo/config.toml` makes the MinGW target the default, for WSL.

#### On Linux or WSL (MinGW cross-compile)

```bash
# one-time setup
sudo dnf install mingw64-gcc-c++          # Fedora;  Debian/Ubuntu: sudo apt install mingw-w64
rustup target add x86_64-pc-windows-gnu

cargo build --release                     # → target/x86_64-pc-windows-gnu/release/*.exe
cargo test --workspace                    # test .exe files run through WSL interop
cargo clippy --workspace --all-targets
tools/package.sh                          # → dist/lwe-setup-<version>.exe
```

**The installer.** `lwe-setup` embeds the release programs, so it's left out of a plain `cargo build`. The package scripts build the programs first, then the installer. The version comes from `[workspace.package]` in `Cargo.toml`.

**Ship builds from the package scripts, not `cargo build`.** Luau is C++, and a plain MinGW `cargo build` links it against `libstdc++-6.dll`, which Windows doesn't include. Those exes run on a PC that has MinGW or MSYS2 on its PATH, but on other PCs they fail with "libstdc++-6.dll was not found". `tools/package.sh` links libstdc++ statically, and it stops with an error if any exe still needs a MinGW DLL. MSVC builds link the C runtime statically through `.cargo/config.toml`.

**Visual check.** `lightweight-wallpaper.exe --render-test <dir>` draws every widget type, including the example custom widgets, to PNG files.

**The app icon.**
- `tools/make_icon.py` generates `assets/lwe.ico` and the PNG sizes in pure Python.
- Each crate's `build.rs` embeds `assets/lwe.rc`.

### Writing a custom widget

Custom widgets are written in [Luau](https://luau.org), a small, fast language based on Lua. No build tools are needed: edit the files, save, and the wallpaper and the settings preview reload them.

**1. Make a folder** in your widgets folder, `%APPDATA%\lightweight-wallpaper\widgets\<id>`. The folder name is the widget's id. **+ Custom ▾ → Open my widgets folder** opens the widgets folder. A widget with the same id as a bundled one replaces it, so copying `analog-clock` there is a good way to start.

**2. Describe it** in `widget.toml`:

```toml
name = "Battery ring"                # shown in the + Custom menu
description = "What it does."        # shown on hover and in its settings
author = "You"
width = 0.15                         # default size, fractions of the monitor
height = 0.25
feeds = ["mouse"]                    # optional: "media", "audio", "mouse"

[[settings]]                         # each one becomes a control in Settings
key = "color"
label = "Colour"
type = "color"                       # bool | number | text | color | choice
default = "#2ee6c8"

[[settings]]
key = "size"
type = "number"
default = 5
min = 1
max = 10
step = 1

[[settings]]
key = "style"
type = "choice"
options = ["round", "square"]
default = "round"
```

**3. Draw it** in `widget.luau`. The script must define `draw(g)`, which is called whenever the widget needs drawing:

```lua
local count = 0          -- top-level variables keep their values between draws

function draw(g)
    local w, h = widget.width, widget.height       -- the widget's size in pixels
    g.rect(0, 0, w, h, "#00000080", { radius = 12 })
    g.text(string.format("%02d:%02d", time.hour, time.minute), 0, 0, w, h, settings.color,
        { align = "center", weight = 600 })
    return 60000 - time.second * 1000 - time.millis   -- redraw at the next minute
end

function click(x, y)     -- optional; needs feeds = ["mouse"]
    count += 1           -- the widget is redrawn after a click
end
```

**What `draw` returns controls the cost.** Return a number of milliseconds to be drawn again after that long; the minimum is 16. Return nothing to be drawn only when something changes: a setting, the song (with the `media` feed), hover or a click (with `mouse`). A widget that returns 1000 costs about as much as the built-in clock. Return small numbers only if you really need smooth motion.

**Drawing (`g`).** Coordinates are pixels inside the widget, and `(0, 0)` is its top-left corner. Colours are strings like `"#ff8800"` or `"#ff880080"` (with alpha).

| Call | Draws |
| ---- | ----- |
| `g.rect(x, y, w, h, color, {radius=, stroke=})` | A rectangle. With `stroke` (a width), only the outline. |
| `g.circle(cx, cy, r, color, {stroke=})` | A circle. |
| `g.line(x1, y1, x2, y2, color, width)` | A line with round ends. |
| `g.path({x1, y1, x2, y2, ...}, color, {stroke=, closed=, fill=})` | Connected lines. With `closed = true` and no `stroke`, a filled shape. |
| `g.text(text, x, y, w, h, color, {size=, font=, weight=, align=, valign=})` | Text in a box, on one line, ending in "…" if too long. `align`: `left`/`center`/`right`; `valign`: `top`/`center`/`bottom`. |
| `g.image(file, x, y, w, h, opacity)` | An image from the widget's own folder, for example `"images/bg.png"`. |
| `g.translate(x, y)`, `g.rotate(degrees, cx, cy)`, `g.scale(sx, sy)` | Move, rotate or scale what's drawn next. |
| `g.push()`, `g.pop()` | Save and restore the current move/rotate/scale. |

Helpers: `rgb(r, g, b, a)` makes a colour from values 0–1; `mix(c1, c2, t)` blends two colours; `fade(c, alpha)` makes a colour more transparent; `print(...)` writes to the engine's log.

**Data the script can read:**

| Name | What it holds |
| ---- | ------------- |
| `widget.width`, `widget.height` | The widget's size in pixels. |
| `settings.<key>` | The values from `widget.toml` as set in Settings. Colours are strings. |
| `time` | `year, month, day, weekday (0 = Sunday), hour, minute, second, millis`, plus `unix`: seconds since 1970, with a fraction, for measuring durations. |
| `media` *(feed `media`)* | `nil` when nothing plays; otherwise `title, artist, app, browser, playing, position, duration` (in seconds). |
| `audio` *(feed `audio`)* | `bands` (64 values, 0–1, bass first), `wave` (256 samples, −1 to 1), `level`, `silent`. |
| `mouse` *(feed `mouse`)* | `hover`: whether the cursor is over the widget. |

**The `audio` feed changes how the widget runs.** It's drawn on the animation layer every frame while sound plays (up to the frame-rate cap), and not at all in silence. Its return value is ignored.

**The sandbox.** Scripts get Luau's `math`, `string`, `table`, `utf8`, `bit32` and `buffer` libraries and nothing else: no files, network, processes or `require`. Each call may run for 25 ms, and loading for 200 ms; a script may use 32 MB of memory and make 20,000 drawing calls per frame. A script that errors or breaks a limit stops, and shows its error in a red box until it's fixed and saved.

**Testing.** The Settings preview runs the real script, with a sample song and spectrum. Images show there as placeholders. The examples in `widgets/` show each feature: `analog-clock` (rotation, timed redraws), `focus-timer` (clicks, `time.unix`) and `audio-orb` (audio, media, state kept between frames).

#### Built-in widgets in Rust

The built-in widgets (clock, Now Playing, visualizer, PC stats, launcher) are Rust, for the lowest cost. Adding one touches each layer once:

1. **Schema:** `crates/lwe-common/src/config.rs`.
   - Add a struct with `#[serde(default)]` and a `placement: Placement` field, and add a `Widget` variant.
   - Extend `placement()`, `placement_mut()`, `title()` and `Config::sanitize`.
2. **Geometry:** pure, tested functions in `crates/lwe-common/src/layout.rs`. The engine and the settings preview share them.
3. **Engine:** a resource struct in `crates/lwe/src/widgets.rs`, made once per config change. Hook it into `Content` in `render.rs`: `new`, `draw`, `ms_until_change`, and `hit` if it takes clicks.
4. **Settings:** a button in `widget_list` (`tabs.rs`), a panel in `widget_props.rs` and a preview in `widgets_preview.rs`.
5. **Render test:** add a sample in `crates/lwe/src/render_test.rs`.

**Rules that keep LWE lightweight:**
- Never redraw on a timer you don't need.
- React to events instead of polling. If Windows offers no event (PC stats), poll slowly and only while the widget is visible.
- Start background threads lazily, and stop them when no visible widget needs them.
- Cache anything expensive, such as text layouts, icons and decoded images.

After a change, run with `LWE_TRACE_DRAWS=1` and check Task Manager. An idle desktop should show about 0% CPU.

**Checking memory.** Look at `lightweight-wallpaper.exe` and `lwe-settings.exe` separately: the Settings window uses much more than the engine, but only while it's open. Things that have cost memory before:
- egui makes its font texture as wide as the graphics card allows (32 MB on some cards), so `MAX_TEXTURE_SIDE` in `lwe-settings/src/app.rs` limits it.
- Windows' fonts are mapped (`lwe-settings/src/fonts.rs`), not read into memory.
- NVIDIA's driver keeps about 50 MB in a program it hasn't seen before, until that program exits. Measure the second run of a new build, not the first. The installer runs `lwe-settings.exe --warm-up` once, which avoids most of it.
- Direct3D is created without the driver's helper threads (`create_d3d` in `lwe/src/render.rs`).

**Settings window tests** (`lwe-settings/src/ui_test.rs`) draw the real window off-screen and click through it. Set `LWE_UI_SHOTS=<dir>` to save what each view looks like, as raw RGBA pixels.

### Other code changes

| I want to…                                     | Look in                                                                                  |
| ---------------------------------------------- | ---------------------------------------------------------------------------------------- |
| Add a background type                          | `Background` in `config.rs`, `Content::set_background` in `render.rs`, `background_tab` in `tabs.rs` |
| Change when a monitor counts as covered or paused | `lwe-common/src/pause.rs`, `geom.rs` (pure), and the occlusion code in `lwe/src/app.rs`  |
| Change music-app or browser detection          | `classify_app` in `lwe-common/src/media.rs`                                              |
| Tune the visualizer's audio analysis           | `lwe-common/src/dsp.rs` (bands, smoothing, silence threshold), `lwe/src/audio.rs` (capture)  |
| Change the tray menu                           | `lwe/src/tray.rs` and the `CMD_*` handling in `lwe/src/app.rs`                           |
| Change what the PC stats widget reads or says  | `lwe-common/src/stats.rs` (reading, wording), `lwe/src/app/stats.rs` (when to read)      |
| Change profiles or import checks               | `lwe-common/src/profile.rs` (tested), `lwe-settings/src/profiles_tab.rs` (GUI)           |
| Change the Settings window's look              | `lwe-settings/src/theme.rs`                                                              |
| Change editor snapping                         | `lwe-settings/src/snap.rs` (unit-tested)                                                 |
| Extend the Luau API or sandbox                 | `lwe-common/src/lua.rs` (runtime, tested); drawing in `lwe/src/script_widget.rs` (Direct2D) and `lwe-settings/src/custom.rs` (preview) |
| Change what the installer does                 | `crates/lwe-setup/src/install.rs`                                                         |

### Known limitations

- Windows only; tested on Windows 11.
- The installer isn't code-signed, so Windows SmartScreen warns about it the first time.
- The engine logs a harmless crash event (`0x87a`) on exit, but **only when it was launched from WSL**. A copy started from Windows exits cleanly.
- PC stats has no temperatures: Windows doesn't give CPU temperature to programs without admin rights.
- The default Now Playing card can be too narrow on a portrait monitor to show the progress bar. Make it wider.
