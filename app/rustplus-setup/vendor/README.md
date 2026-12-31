# Vendored RustPlusApi.Fcm / RustPlusApi.Fcm.Registration

Source: <https://github.com/HandyS11/RustPlusApi> (MIT), commit
`1bc4556ba1a3b39c16ff2f6fb9e0616671cfa5a5` (NuGet 2.0.0-beta.12).

Local changes (RustCopilot):

- `Steps/Browser/LoginProfile.cs`: added `OpenPersistent(directoryPath)` — a profile
  directory that stays on disk between logins (no-op deleter, lock file still taken).
- `Steps/SteamLoginService.cs`: when the `RUSTCOPILOT_STEAM_PROFILE_DIR` environment
  variable is set, the Steam login uses that persistent profile instead of a fresh
  temporary one (stale `DevToolsActivePort` is removed first). The login browser then
  remembers cookies and the Steam session, so repeat logins only need "Sign in".
- Both `.csproj` files target `net10.0` only and pin package versions explicitly
  (the original repo uses Central Package Management).
