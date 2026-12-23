# Releasing and packaging

emuforge frontend is built and attested automatically by GitHub Actions
([`.github/workflows/ci.yml`](https://github.com/emuforge/frontend/blob/main/.github/workflows/ci.yml) and
[`.github/workflows/report.yml`](https://github.com/emuforge/frontend/blob/main/.github/workflows/report.yml)) using `forge`'s shared release
scripts. Every CI run starts by refreshing `assets/titles/*.tsv` and `arcade-no-pictures.txt` from
each emulator repository's `main` branch (`tools/sync-titles.py --from-github`) so all platform
packages ship with the latest compatibility title lists even as databases grow or shrink.

## Release channels and filenames

- **Nightly pre-releases:** published on every push to `main`, tagged by the 7-character commit SHA
  with `emuforge-<sha>-<platform>...` filenames.
- **Stable releases:** cut by an owner via `./harness release frontend <version> --yes`, published
  with `prerelease: false`, `make_latest: true`, and clean SHA-free filenames
  (`emuforge-<platform>...`) so `/releases/latest/download/...` URLs remain constant.

## Published artifacts

Every release includes `SHA256SUMS` and GitHub build provenance attestations (`gh attestation
verify <file> -R emuforge/frontend`):

- **Linux `x86_64` and `aarch64` (glibc 2.28+ and Alpine musl):** `emuforge-<arch>-linux-<libc>.AppImage`
  and `emuforge-<arch>-linux-<libc>.tar.gz`.
- **macOS universal (`arm64` + `x86_64`, macOS 12+):** `emuforge-universal-macos.zip` containing
  ad-hoc signed `emuforge.app`.
- **Windows `x86_64`:** `emuforge-x86_64-windows.zip` portable archive with static MSVC CRT.
- **Android `arm64`:** `emuforge-arm64-android.apk` signed with emuforge's release keystore and
  packaging the official arm64 cores from the hub manifest.
- **iOS `arm64`:** `emuforge-arm64-ios.ipa` unsigned/ad-hoc sideloadable IPA packaging the official
  arm64 core frameworks and `MoltenVK.framework`.

## Local release builds

From a workspace containing sibling `forge` and `frontend` checkouts:

```sh
ID=emuforge PACKAGE=frontend ../forge/release/build-linux.sh . local
ID=emuforge PACKAGE=frontend ../forge/release/build-macos.sh . local
ID=emuforge PACKAGE=frontend ../forge/release/build-windows.sh . local
```
