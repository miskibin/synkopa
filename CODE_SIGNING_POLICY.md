# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

## What is signed

The Windows release of Synkopa: the application (`Synkopa.exe`) and its installer
(`Synkopa_<version>_x64-setup.exe`), published on the
[GitHub releases page](https://github.com/miskibin/synkopa/releases). Only binaries built by
the release workflow ([`.github/workflows/release.yml`](.github/workflows/release.yml)) from
this repository's source, on GitHub-hosted runners, are submitted for signing. Third-party
binaries are never signed with this certificate.

The macOS and Linux packages are not covered by this policy. Every package, on every system,
also carries a separate updater signature that the in-app updater checks (see
[docs/releasing.md](docs/releasing.md)).

## Team and roles

- Committers and reviewers: the [repository's maintainers](https://github.com/miskibin/synkopa/graphs/contributors)
  with write access, currently [@miskibin](https://github.com/miskibin). Changes from anyone
  without write access are reviewed in a pull request before they are merged.
- Approvers: [@miskibin](https://github.com/miskibin). Every signing request is approved by hand
  in SignPath before anything is signed.

All team members use multi-factor authentication for GitHub and SignPath.

## Privacy

Synkopa has no accounts. Desktop usage statistics are off until explicitly enabled.
It connects to other systems for:

- **Optional usage statistics.** Enable sharing on the start screen or in What's new, or switch it
  on or off in Settings → Updates. Skipping the offer leaves it off. The app sends separate
  counter increments to `https://synkopa.vps3.simafri.cloud/usage` for the OS family, release,
  daily and calendar-month activity, opt-in and returns 1, 7 and 30 days later, playback,
  recording starts, project opens and saves and audio, stem and video exports. No project data,
  paths or install ID. Network infrastructure sees the IP and standard HTTP headers in transit.
  The counter stores only daily totals. Turning this off clears local counting history and stops
  future reports. Individual contributions cannot be isolated from the totals.

- **Update checks.** Installed copies fetch `latest.json` from this repository's GitHub releases
  and, when a newer version is published, download it from there. Turn this off with
  Settings → Updates → **Update automatically**.
- **Downloads you start.** Sampled instruments, sample kits and the stem, chord and pitch models
  are downloaded from GitHub or Hugging Face when you choose to download them.
- **Links you open.** Help, Ask ChatGPT, Discord and the website open in your browser.

Nothing about you, your projects or your audio is sent anywhere.

## Reporting

Report a signed binary that you think was not built from this repository, or any other misuse
of the certificate, in a [GitHub issue](https://github.com/miskibin/synkopa/issues) or to
[SignPath Foundation](https://signpath.org).
