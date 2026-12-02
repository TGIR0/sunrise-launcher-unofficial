# Sunrise Launcher (Unofficial)

An unofficial, free, open-source Windows x64 fork based on [sunrise-org/sunrise-launcher](https://github.com/sunrise-org/sunrise-launcher) for [Sunrise](https://github.com/sunrise-org/sunrise).

## What differs from upstream

- **Unofficial branding & services:** Marked unofficial, uses its own distinct geometric icon, clears Sunrise's official `MSA_CLIENT_ID`, disables official Sunrise telemetry/heartbeats by default, and publishes self-updates under `TGIR0/sunrise-launcher-unofficial` signed with this fork's own Ed25519 key.
- **Offline profiles (`src/offline/profile.rs`, `src/offline_ui.rs`):** Create, switch, and remove multiple local offline player names with standard Minecraft v3 offline UUIDs (`OfflinePlayer:<name>`). Launches `sunrise-client.exe` with `--name <username>` and no `--session-file`.
- **100% local game file preparation (`src/offline/source.rs`):** Zero downloads from Mojang servers in offline mode. Auto-detects or accepts your local Prism Launcher folder (passed directly to `sunrise-prepare.exe --prepare --prism-dir <PATH> --complete`, requiring no separate `server.jar`) or local `.minecraft` folder, plus local Java 25 discovery from Prism's `java/` folder and system paths.
- **Official game builds & native mod SDKs:** Game releases (`sunrise-windows-x64.zip`) and prebuilt native mod SDKs (`sdk-<sha>`) are fetched directly from `sunrise-org/sunrise` and verified against Sunrise's official Ed25519 keys.
- **Daily upstream auto-sync & lightweight Windows CI:** `.github/workflows/fork-sync.yml` merges `sunrise-org/sunrise-launcher` (`main`) daily and triggers `.github/workflows/fork-release-windows.yml` to build a size-optimized (`opt-level=s`, `lto=thin`, stripped) Windows x64 portable zip.

## Licence

Licensed under the same terms as upstream: [PolyForm Shield 1.0.0](LICENSE) with the Sunrise Additional Terms 1.0 (and [MIT](LICENSES/MIT-Horizon.txt) for inherited Horizon code).
