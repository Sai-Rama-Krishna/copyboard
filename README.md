<p align="center">
  <img src="assets/brand/app-icon.png" width="128" alt="CopyBoard icon">
</p>

<h1 align="center">CopyBoard</h1>

<p align="center">A fast, private clipboard history for macOS.<br>
Press <kbd>⌘</kbd><kbd>⇧</kbd><kbd>V</kbd> in any app, pick something you copied earlier, and it's pasted.</p>

---

## Features

- **Everything you copy, in one list:** text, links, images and files.
- **Instant search** and filters for Pinned, Text, Links, Images and Files.
- **Auto-paste:** choose an item and it's pasted straight into the app you were using.
- **Pin** items you use often. Pinned items are never removed when the history fills up or is cleared.
- **Keyboard first:** <kbd>↵</kbd> paste, <kbd>↑</kbd><kbd>↓</kbd> select, <kbd>⌘P</kbd> pin, <kbd>⌘⌫</kbd> delete, <kbd>esc</kbd> close.
- **Stays out of the way:** lives in the menu bar, and only shows a Dock icon while its window is open.
- **Private by design:**
  - Everything stays on your Mac. Nothing is uploaded anywhere.
  - Password managers (1Password, Bitwarden, LastPass, KeePassXC, Apple Passwords, Keychain Access) are ignored by default, and you can add any other app.
  - Content that apps mark as concealed or temporary is never saved.
- **Pause capture** at any time from the menu bar or Settings.
- **Open at login** (optional) and an adjustable history size (200 to 20,000 items).

## Install

> CopyBoard is not yet signed with an Apple Developer ID, so macOS will warn you the first time you open it.

1. Download the latest `CopyBoard_x.y.z_universal.dmg` from [Releases](../../releases). It works on Apple Silicon and Intel Macs running macOS 12 or later.
2. Open the DMG and drag **CopyBoard** into **Applications**.
3. Open CopyBoard. macOS will say it can't verify the app. Click **Done**, then go to **System Settings → Privacy & Security**, scroll down, and click **Open Anyway** next to the CopyBoard message. You only need to do this once.

### Turn on auto-paste

Without extra permission, CopyBoard copies the item you choose and you press <kbd>⌘V</kbd> yourself. To have it paste for you:

1. Click **Allow…** on the orange banner in CopyBoard, or in Settings → Auto-paste.
2. In **System Settings → Privacy & Security → Accessibility**, switch on **CopyBoard**.

The banner disappears a few seconds after the permission is on. CopyBoard uses this permission only to press <kbd>⌘V</kbd> in the app you were using.

> **Banner still showing, even though CopyBoard is already switched on?** This happens after installing a different version. Because CopyBoard isn't signed with a Developer ID yet, macOS ties the permission to one exact build, and switching it off and on doesn't update that. Fix: in **Accessibility**, select **CopyBoard**, click **−** to remove it, then click **Allow…** in CopyBoard and switch it on again.

### Updating

1. Quit CopyBoard (menu-bar icon → **Quit CopyBoard**).
2. Download the new DMG and drag **CopyBoard** into **Applications**, replacing the old one. Your history and settings are kept.
3. Open it, then redo the auto-paste permission: remove **CopyBoard** from **Accessibility** with **−**, click **Allow…**, and switch it on.

## Usage

| Action | How |
|---|---|
| Open CopyBoard | <kbd>⌘</kbd><kbd>⇧</kbd><kbd>V</kbd> from any app, or click the menu-bar icon |
| Paste an item | Click it, or select it and press <kbd>↵</kbd> |
| Search | Just start typing |
| Pin / unpin | <kbd>⌘P</kbd> or the **Pin** button |
| Delete an item | <kbd>⌘⌫</kbd> or the **Delete** button |
| Pause capture | Menu-bar icon → **Pause Capture**, or Settings |
| Quit | Menu-bar icon → **Quit CopyBoard** |

Your history is stored in `~/Library/Application Support/com.rk.copyboard/`. To erase everything, quit CopyBoard and delete that folder.

## Build from source

You need [Node.js](https://nodejs.org/) 20 or later, [Rust](https://rustup.rs/), and the Xcode Command Line Tools (`xcode-select --install`).

```bash
git clone https://github.com/Sai-Rama-Krishna/copyboard.git
cd copyboard
npm install
npm run tauri dev
```

| Command | What it does |
|---|---|
| `npm run tauri dev` | Runs the app with live reload |
| `npm run tauri build` | Builds `CopyBoard.app` for your Mac |
| `npm run dmg` | Builds a universal (Apple Silicon + Intel) DMG |
| `cd src-tauri && cargo test` | Runs the Rust tests |

The universal DMG needs both Rust targets:

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
```

**Note for developers:** in `npm run tauri dev` the app runs as a plain binary started from your terminal. That means:

- the Dock shows a generic icon;
- macOS asks for Accessibility permission for your terminal or editor instead of CopyBoard.

To test the icon, the permission banner and auto-paste, use the built app from `npm run tauri build`.

### Project layout

```
src/                 React + TypeScript UI (list, search, settings)
src-tauri/src/
  lib.rs             App setup, window, tray menu, global shortcut, commands
  capture.rs         Watches the clipboard and saves new items
  db.rs              SQLite history, pins, settings, excluded apps
  assets.rs          Image storage and thumbnails
  mac.rs             Native macOS: pasteboard, Accessibility, ⌘V keystroke
src-tauri/icons/     App and menu-bar icons (generated, see below)
assets/brand/        Logo source files
scripts/             DMG build script
```

To change the app icon, edit `assets/brand/app-icon.png` (1024×1024) and run:

```bash
npx tauri icon assets/brand/app-icon.png
```

Then delete the generated `src-tauri/icons/android` and `src-tauri/icons/ios` folders; this is a Mac-only app.

Built with [Tauri 2](https://tauri.app/), React and Rust.

## Contributing

Bug reports and pull requests are welcome. Please open an issue first for larger changes, and run `cargo test` before sending a pull request.

## License

[MIT](LICENSE) © 2026 Rama Krishna
