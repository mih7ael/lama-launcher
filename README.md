<p align="center">
  <img src="src/assets/brand/wordmark.png" alt="LAMA LAUNCHER" width="420">
</p>

<p align="center">
  <b>One click starts your game and everything you use with it.</b><br>
  A lightweight game launcher for Windows. All your games in one library, and your apps opened and closed with them.
</p>

<p align="center">
  <a href="https://github.com/mih7ael/lama-launcher/releases"><b>⬇ Download for Windows</b></a>
  &nbsp;·&nbsp;
  <a href="https://discord.gg/DSuF6XgXMG"><b>💬 Join the Discord</b></a>
</p>

![LAMA LAUNCHER library](docs/library.png)

## Features

- **Every game in one place.** LAMA finds games from Steam, Epic Games, GOG, EA app, Ubisoft Connect, Battle.net, Rockstar, Riot Games, Xbox, Amazon Games and Roblox. You can add any other game or folder by hand.
- **Profiles.** Start a game together with the apps you use while playing, such as Discord, OBS or Spotify. LAMA closes them again when the game ends. Profiles can be picked automatically, for example on weekday evenings.
- **Playtime and activity.** See every session, your weekly recap and your most played games. Playtime that Steam and GOG Galaxy already recorded is imported.
- **Collections.** Make your own collections, drag games into them, or let smart collections fill themselves.
- **Quick launcher.** Press <kbd>Ctrl</kbd> + <kbd>Space</kbd> from anywhere to search and start a game.
- **Controller mode.** Move around and start games with an Xbox-compatible controller.
- **Gaming power plan.** Optionally switch Windows to a faster power plan while you play, and back afterwards.
- **Desktop shortcuts** for any game or profile.
- **7 languages:** English, Deutsch, Hrvatski, Français, Español, Русский, Norsk.

![LAMA LAUNCHER home](docs/home-screen.png)

## Light by design

- No account, no ads, no telemetry.
- Nothing runs in the background. When LAMA is closed to the tray, its window is unloaded.
- Everything stays on your PC. The only internet use is downloading cover art from the stores' own servers.

## Install

1. Download the file ending in `x64-setup.exe` from the [releases page](https://github.com/mih7ael/lama-launcher/releases).
2. Run it. It installs for your Windows user only and needs no administrator rights. The `.msi` is also there if you want to install for all users; that one asks for admin rights.

> **"Windows protected your PC"?** The installer isn't code-signed yet, so Windows SmartScreen warns about it. Click **More info → Run anyway**. You can check every line of the code here, and each release is built by GitHub Actions from this repository.

Requires Windows 10 or 11 (64-bit).

## Bugs and feedback

LAMA is in beta. Found a bug or have an idea? Post it in **#bug-reports** on the [Discord](https://discord.gg/DSuF6XgXMG) (one post per bug, please). You can also open an [issue](https://github.com/mih7ael/lama-launcher/issues) here on GitHub. In the app, Settings → About has a button that opens the Discord.

## Build from source

You need [Node.js](https://nodejs.org) and [Rust](https://rustup.rs).

```powershell
npm ci
npx tauri build
```

The installers end up in `src-tauri/target/release/bundle/`.

## License

[GPL-3.0](LICENSE). Game names and cover art in the screenshots belong to their respective owners.
