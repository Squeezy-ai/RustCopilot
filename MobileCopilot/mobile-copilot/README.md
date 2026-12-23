# RustCopilot Mobile (Android)

Android companion client for RustCopilot.

## Current implementation

- Rust+ connection through the official Facepunch companion relay.
- Team chat send/read.
- SteamID64 and BattleMetrics player lookup.
- Local demo mode for checking the interface without a Rust server.
- Tauri 2 frontend and Rust backend.

## Build prerequisites

- Node.js 20+
- Rust stable with the Android target installed
- Android Studio / Android SDK and NDK
- Tauri CLI 2

Install frontend dependencies:

```bash
npm install
```

Generate Android project files if needed:

```bash
npx tauri android init
```

Build an APK:

```bash
npx tauri android build --apk
```

The app uses the Rust+ relay, so a real connection requires the Server ID, SteamID64, and Player Token from the Rust+ pairing credentials. The legacy IP/port fields are optional and are retained only for configuration compatibility.

## Security notes

- TLS certificate verification remains enabled.
- Chat and tracker values are rendered with DOM text nodes, not HTML injection.
- Do not commit personal Rust+ pairing tokens or Steam credentials.
