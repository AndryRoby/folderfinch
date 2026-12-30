# FolderFinch

A fork of [rustyfiles](https://github.com/gelenmedya/rustyfiles) by Özer Güzel ([gelenmedya](https://github.com/gelenmedya)) that looks and is arranged like Windows File
Explorer, and has a right-click menu you can edit in one text file.

rustyfiles is a fast file manager written in Rust, and nearly everything in this program is its author's work: tabs, dual panes,
archives that open like folders, previews, fast copying. If you like it, look at [the original](https://github.com/gelenmedya/rustyfiles)
first and [support its author](https://github.com/sponsors/gelenmedya). FolderFinch is for people who tried another file manager and
went back because everything was somewhere else.

For Windows 11, x64, MIT license. Based on rustyfiles 1.3.5.

![A right click on a file opens the menu, the submenu File manage shows the names to copy, typing "ren" leaves only Rename, and the sidebar opens a pinned folder](docs/demo.gif)

The folders in the pictures are made up, and the address bar shows only the folder's name. For the pictures the submenu *Copy path* was cut
down to names (it reads *Copy name* there), so that no path from our own disk is visible. In the program it starts with the full path.

## What is different from rustyfiles

| | rustyfiles 1.3.5 | FolderFinch |
| --- | --- | --- |
| Look | its own, with a File Explorer look in Settings | the File Explorer look from the first start |
| Sidebar | its own sections | Home, Gallery, your pinned folders, This PC, Network, Linux, in Explorer's order, each opening to what is in it |
| Right-click menu | its own menu, with programs' commands in the program itself | a menu from one text file, with programs' commands in a separate process |
| First start | asks you to set things up | takes over the folders pinned in Explorer and whether it shows hidden files and extensions |
| Updates | checks every two hours, can be turned off | never looks for them |
| Install | its own installer | the program is its own installer: one file, no administrator rights |
| Systems | Windows, macOS, Linux | Windows only |

The rest of rustyfiles is still there, including its own menu and sidebar in Settings. What this fork turned off are its updates: new
versions are only on this page.

## The menu

![The menu on a file, with the submenu File manage open: Copy name, Copy as path, Change extension, Select, Take ownership, Show or hide, File attributes](docs/menu-dark.png)

- **One text file.** Items, their order, icons, submenus and your own commands are lines in `menu.txt`. Right-click an empty place,
  then *File manage*, *Edit this menu*. A wrong line is reported at the bottom of the menu, the rest works.
- **Type to narrow it down.** Open the menu and start typing: `ren` leaves Rename, `zip` leaves what has to do with zip, submenus
  included.
- **It opens at once.** On our PC the menu was on the screen 11 ms after the click (median of 40, the slowest 32 ms). With the
  processor half busy it was 19 ms, the slowest 91 ms. Commands of other programs are remembered from the last time and checked in the background; the first time for a
  kind of file they appear a moment later.
- **A crashing extension stays outside.** The commands other programs add (7-Zip, your antivirus) are loaded by a helper process.
  When one of them crashes, the menu stays open with the basic commands.
- **What you use most can stand on top**, counted on your PC only, by kind of file. No file names are stored.
- **File manage** has the everyday small things: copy the path, the name or the name without its extension, change the extension,
  file attributes, take ownership.

```
menu:
  windows open
  Open with VS Code | E943 | run code.exe {path} | one file
  > Terminal | E756
      Windows PowerShell | E756 | run powershell.exe -NoExit
  ---
  windows cut, copy
  windows *
```

A file name is never handed to `cmd` or PowerShell: a file called `a & something.txt` would be run by them. The menu refuses such a
line and says so.

## Install

Download `FolderFinch-Setup.exe` from [Releases](https://github.com/AndryRoby/folderfinch/releases/latest) and open it. It copies
itself to `%LOCALAPPDATA%\Programs\FolderFinch` and starts. The file is not signed, so Windows may ask: *More info*, *Run anyway*.
The SHA-256 of the program is in the release notes.

File Explorer stays what opens your folders. If you want FolderFinch there, turn it on in Settings, it is one switch for your account
only.

**To go back:** Windows Settings, Apps, FolderFinch, Uninstall. The switch above is turned off first, then the program and its settings
are deleted. Your files are not touched.

Opening `FolderFinch-Setup.exe` of a newer version installs it over the old one and keeps your settings.

## Privacy

The program does not connect to the internet by itself. No telemetry, no accounts, no update check. Network drives and shared folders
are reached through Windows, as in File Explorer, and computers on your network are looked for when you open Network in the sidebar.
Details are in [PRIVACY.md](PRIVACY.md).

## Good to know

- Only tried on Windows 11, x64. On ARM64 it was not built.
- Taking ownership of files needs Windows' administrator prompt and cannot be undone in one step. The menu asks first.
- The menu is in English or Slovak. What other programs and some parts of Windows add to it is in the language of your Windows.
- Some pages in Settings still describe parts of rustyfiles that this fork does not use, such as its add-ons.
- Do not make both rustyfiles and FolderFinch the default file manager at once. They keep their settings apart.

## Build

Rust 1.100 and the Visual C++ build tools:

```
cargo build --release -p rf-app --bin rustyfiles
```

The program is `target\release\rustyfiles.exe`. Rename it to `FolderFinch-Setup.exe` and open it to install it, or run it with a folder.

What this fork adds is in `crates/quickmenu` (the menu), `crates/rf-app/src/own_menu.rs`, `own_install.rs`, `explorer_sidebar.rs` and
`assets/explorer-preset.toml`. [CHANGES.md](CHANGES.md) lists every file of the original that was changed.

## License

MIT, as the original. Copyright of rustyfiles: Özer Güzel (gelenmedya). Changes: ARLing s. r. o. The libraries in the
program and their licence texts are in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), fonts and icons in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). The program has the list too: Settings, About.

Problems with FolderFinch belong [here](https://github.com/AndryRoby/folderfinch/issues), not to the author of rustyfiles.
