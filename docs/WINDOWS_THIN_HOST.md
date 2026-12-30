# Windows thin host and companion library (#212)

This note records the Issue #212 packaging evaluation and the Windows portable layout. It does not change GPU handover policy (#86 / #176).

## Scope

- Windows **portable/release packages** and the local Windows Release layout ship a thin `nomder.exe` plus `nomder.dll`.
- The thin host keeps a fixed `THIN_VERSION`, checks only the ABI version, and is linked with MSVC `/Brepro` and `/DEBUG:NONE` so its bytes stay stable across application builds.
- `cargo run`, debug builds, Linux and macOS keep the ordinary single-file executable.
- Optional feature plug-ins and lazy loading remain the separate TODO item.

## x64 baseline on this machine

Measured on 2026-12-29 from isolated Release build `0.2.24+dev.2545397`, SHA-256 `30d35c64a71e33427f62d01a30225db562227504113faeff7e4543bb24dd552a`, 65,771,008 bytes.

Environment:

- Windows 10 Pro 10.0.19045, x64
- Intel Core i7-6700HQ, Intel HD Graphics 530
- Microsoft Defender product `4.18.26110.10`
- **Real-time protection was already off** (`RealTimeProtectionEnabled=False`). Measurements did not change Defender settings, exclusions, or other security controls.
- Isolated `NOMDER_STATE_DIR`, `NOMDER_REMOTE_IMAGES=0`, fixture Markdown opened by argument.

Times are milliseconds from the launch request.

| Scenario | n | CreateProcess p50 / p95 | First useful frame p50 / p95 | First accepted input p50 / p95 |
| --- | ---: | --- | --- | --- |
| Repeat launch, same path | 7 | 1014 / 1142 | 3101 / 3341 | 3364 / 3607 |
| Fresh copy to a new folder | 5 | 1826 / 2593 | 4185 / 6598 | 4487 / 6986 (n=4) |

In-process log times, which start after `app::run()`:

| Scenario | First frame log p50 | First input log p50 |
| --- | ---: | ---: |
| Repeat | 2043 | 2314 |
| Fresh copy | 2161 | 2352 |

Observations:

- Pre-process `CreateProcess` is about 1.0 s on repeat launch and about 1.8 s on a fresh copy, even with Defender real-time protection already disabled.
- After the process exists, first useful content is dominated by GPU-first window creation (`CpuFirst::Off`), not by the thin-host question.
- One fresh-copy sample missed first-input capture; that sample is omitted from the input summary only.
- True reboot cold start was not run.
- Windows ARM64 was not measured on this x64 machine. Linux is not a substitute.

OpenCode's published 30–36 ms/MiB Defender figures are **not** Nomder results.

## Packaged thin-host comparison on the same x64 machine

Packaged artifacts: host `nomder.exe` 259,072 bytes SHA-256 `2f4479247b88d78f2b71f47874e956f96619c6446bb2b5ae5bfe00047fe28a18`; library `nomder.dll` 65,659,392 bytes SHA-256 `e2f592bd94e7307e9f34fb802772bbf6d203755714e99625e183db158fecfaed`. Build version `0.2.24+dev.2545397.dirty`.

| Scenario | n | CreateProcess p50 / p95 | App entry p50 / p95 | First useful frame p50 / p95 | First accepted input p50 / p95 |
| --- | ---: | --- | --- | --- | --- |
| Packaged repeat | 7 | 10 / 23 | 49 / 114 | 2254 / 3437 | 2497 / 2848 (n=6) |
| Packaged fresh copy | 5 | 70 / 88 | 1901 / 2200 | 4266 / 6297 | 4527 / 6408 (n=4) |

Compared with the single-file baseline on this machine:

- Repeat launch: CreateProcess fell from ~1014 ms to ~10 ms; first useful frame p50 fell from 3101 ms to 2254 ms; first accepted input p50 fell from 3364 ms to 2497 ms.
- Fresh copy: CreateProcess fell from ~1826 ms to ~70 ms, but library load moved into app-entry time (~1901 ms). First useful frame p50 was 4266 ms versus 4185 ms for the single-file fresh copy, so this scenario did **not** show a first-frame improvement.
- Missing `nomder.dll` exits 1 with a clear error. A truncated/corrupt library fails to load and exits 1.
- Startup log records `host_kind=thin` and the same GPU-first policy. No document text or paths were added to logs.

These numbers are from one Windows 10 x64 machine with Defender real-time protection already disabled. They are not ARM64 results and not a Defender-on measurement.

## Packaged layout

`scripts/package_windows.ps1` stages:

- `nomder.exe` — `nomder-win-host`, loads only `nomder.dll` beside itself
- `nomder.dll` — the existing application as a `cdylib`
- `nomder.ico`, `README.md`

The host refuses to start when the library is missing, unloadable, missing exports, or ABI-mismatched. It does not require the host and DLL to share a build string. File associations still point at `nomder.exe`. Development `cargo run` continues to launch the single-file binary. `bootstrap.ps1` also stages the thin pair under `target/release/packaged/`.

GitHub Actions remain paused. `.github/workflows/windows-portable.yml` still copies the single-file executable; updating that workflow needs owner application.

## Unverified

- Windows ARM64 hardware
- Signed Authenticode packages (current portable archives are unsigned SHA-256 sidecars)
- Reboot cold start
- Measurements with Defender real-time protection enabled
