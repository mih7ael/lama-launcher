# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

## Team

- Committers and reviewers: the LAMA LAUNCHER maintainers
- Approvers: the LAMA LAUNCHER owner

## What is signed

Only the installers built by this repository's GitHub Actions workflow
(`.github/workflows/release.yml`) from a tagged commit are signed. Nothing
built on a personal computer is signed.

## Privacy

LAMA LAUNCHER has no account, no analytics and no telemetry. Its only
network requests download cover art for the user's games from the stores'
own servers (Steam, GOG and Epic Games, HTTPS only). For a game without a
known store ID, the game's name is sent to Steam's store search to find its
cover. Everything else, including playtime, profiles and settings, stays on
the user's PC.
