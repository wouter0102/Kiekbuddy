# Windows code signing with SignPath Foundation

Kiekbuddy's Windows installer is set up for **free code signing via SignPath
Foundation** (Open Source Code Signing). The SignPath Foundation certificate is
issued to *SignPath Foundation*, so Windows shows **SignPath Foundation** as the
publisher rather than an "Unknown publisher" warning.

This is separate from Tauri's updater signature (`.sig` / `latest.json`), which
proves update authenticity to Kiekbuddy's built-in updater. Both are present on
a signed release.

## One-time setup (after SignPath accepts the project)

1. **Apply** at <https://signpath.org/apply> with the Kiekbuddy repository.
   The application requirements (OSS license, documented releases, MFA, roles,
   code signing policy) are covered by:
   - [`LICENSE`](../LICENSE) (MIT)
   - [`README.md` → Code signing policy](../README.md#code-signing-policy)
   - [`PRIVACY.md`](../PRIVACY.md)
2. In SignPath, create/configure the project:
   - Add the **GitHub.com** trusted build system to the organization and link
     it to the project.
   - Install the **SignPath GitHub App** for the repository (required for
     audit-log evaluation).
   - Project slug: `kiekbuddy` (or any slug; store it in the repository
     variable below).
   - Signing policies: `release-signing` (Foundation certificate) and
     optionally `test-signing` (SignPath test certificate for dry runs). The CI
     user is the submitter; the repository owner is the approver.
   - Create a CI user + API token with submitter permission on the project.
3. Create the two **artifact configurations** with these exact slugs, copying
   the XML from `signing/signpath/`:
   - `kiekbuddy-app-exe` ← `signing/signpath/kiekbuddy-app-exe.xml`
   - `kiekbuddy-installer` ← `signing/signpath/kiekbuddy-installer.xml`

   Both take a required `version` parameter (the value from
   `crates/kiekbuddy-desktop/tauri.conf.json`) and restrict the signed PE
   metadata to `ProductName=Kiekbuddy`, `ProductVersion`/`FileVersion=version`.
4. Add GitHub configuration (Settings → Secrets and variables → Actions):

   | Name | Kind | Value |
   |---|---|---|
   | `SIGNPATH_API_TOKEN` | Secret | API token for the SignPath CI user |
   | `SIGNPATH_ORGANIZATION_ID` | Variable (or secret) | SignPath organization ID (GUID) |
   | `SIGNPATH_PROJECT_SLUG` | Variable (or secret) | Project slug, e.g. `kiekbuddy` |
   | `SIGNPATH_SIGNING_POLICY` | Variable (optional) | Defaults to `release-signing` for tag releases |
   | `SIGNPATH_REQUIRED` | Variable (optional) | Set to `true` after onboarding so tag releases fail instead of silently falling back to unsigned |

5. Make sure the existing `TAURI_SIGNING_PRIVATE_KEY` and
   `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` secrets are still configured.

## How the release workflow signs

On a `v*` tag (or a manual run with a signing policy):

1. Builds `kiekbuddy-desktop.exe` with `tauri build --no-bundle`.
2. Stages it as `Kiekbuddy.exe`, uploads it as a GitHub artifact, and submits
   **SignPath request #1** (`kiekbuddy-app-exe`). **Approve it in SignPath.**
3. Verifies the returned executable with `Get-AuthenticodeSignature` (valid
   timestamped signature by SignPath Foundation for `release-signing`).
4. Copies the signed executable back into `target/release/` and bundles the
   NSIS installer around it with `tauri bundle --bundles nsis --no-sign
   --no-binary-patching --config '{"bundle":{"createUpdaterArtifacts":false}}'`.
   The inner executable is verified byte-for-byte against the signed one.
5. Uploads the installer and submits **SignPath request #2**
   (`kiekbuddy-installer`). **Approve it in SignPath.**
6. Verifies the signed installer, then runs
   `tauri signer sign --app-version <version>` over the **final signed
   installer** to create the updater `.sig` used by `latest.json`.

Each release therefore needs two manual approvals in the SignPath dashboard
(typically each waits up to 2 hours in the workflow; the job allows 330
minutes).

Without SignPath secrets/variables, tag releases still build an **unsigned**
installer with a workflow warning (until `SIGNPATH_REQUIRED=true` is set).

## Testing

After adding the secrets/variables, run a manual dry run on `main` using the
SignPath test certificate:

```bash
gh workflow run release.yml --ref main -f signing_policy=test-signing
```

Approve the two requests in SignPath; the workflow artifacts contain the
test-signed installer. No GitHub Release is published for a non-tag run. Once a
real tag release succeeds, set `SIGNPATH_REQUIRED=true`.

## Verifying a release locally (Windows)

```powershell
Get-AuthenticodeSignature .\Kiekbuddy_0.1.9_x64-setup.exe |
  Format-List Status, StatusMessage, SignerCertificate, TimeStamperCertificate
```

`Status` should be `Valid`, the signer subject should contain
`SignPath Foundation`, and a timestamp should be present.

## SmartScreen

Signing removes the "Unknown publisher" warning flag on the files, but
SmartScreen reputation still builds over time for any new publisher/certificate.
Signed releases from the same publisher inherit reputation; early downloads may
still show "Windows protected your PC" until reputation accumulates. You can
optionally submit a release installer to
<https://www.microsoft.com/en-us/wdsi/filesubmission/> for review.
