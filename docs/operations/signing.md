# Signing

Two different kinds of signature protect a Sommerfeld download.

## 1. The updater signature (always on)

Every update artifact is signed with Sommerfeld's Tauri updater key (minisign). The app checks the signature against the public key compiled into it before installing anything, so an update can only come from the release workflow.

- Public key: `plugins.updater.pubkey` in `app/src-tauri/tauri.conf.json`.
- Private key and its password: the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, and an offline backup held by the maintainer. **Never commit it.** If it's lost, existing installs can't be updated any more (users would have to reinstall a build with a new key); if it leaks, rotate it the same way.
- To create a new key: `npx tauri signer generate -w <file>` in `app/`, then update the secrets and the public key.

## 2. Code signing (per platform)

Code signing tells the operating system who published the installer. Without it, Windows SmartScreen warns ("More info", "Run anyway") and macOS refuses to open the app until it's approved (right-click, Open). Nightlies can ship unsigned; stable should not.

### macOS: Developer ID and notarization

Needs an Apple Developer Program membership. Create a **Developer ID Application** certificate, export it with its private key as a `.p12`, and an app-specific password for the Apple ID. Then set these repository secrets; the release workflow signs and notarizes automatically when they exist:

| Secret | Value |
|---|---|
| `APPLE_CERTIFICATE` | The `.p12`, base64-encoded (`base64 -i cert.p12`) |
| `APPLE_CERTIFICATE_PASSWORD` | The `.p12` password |
| `APPLE_SIGNING_IDENTITY` | For example `Developer ID Application: Your Name (TEAMID)` |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | The Apple ID, its app-specific password, and the team id, for notarization |

### Windows

Either service works; both sign in CI without a hardware token.

- **Azure Artifact Signing** (formerly Trusted Signing): an Azure account, an identity check, a certificate profile. Tauri signs through `bundle.windows.signCommand` with Microsoft's `trusted-signing-cli`.
- **SignPath Foundation**: free for open-source projects; the certificate names SignPath Foundation as the publisher. Signing runs as a SignPath step on the built installer.

Neither is wired up yet: the release workflow gets the matching step once an account exists. No certificate removes SmartScreen's warning at once; it fades as a signed publisher builds reputation.

### Linux

Packages aren't code-signed; the release page lists them with the updater signatures, and the AppImage update is signed like the others.
