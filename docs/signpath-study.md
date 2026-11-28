# Study: code signing through the SignPath Foundation

Status: **study only** (2026-11-28). Nothing in the release chain changes:
`.github/workflows/release.yml` still signs with Azure Artifact Signing, as
described in [releasing.md](releasing.md). This document lists what moving to
the SignPath Foundation's free open source programme would take, so the
maintainer can decide.

Items marked **To verify** were not confirmed from a primary source while
writing this study and must be checked on signpath.org / docs.signpath.io (or
with the Azure portal) before any decision.

## Sources

Read on 2026-11-28:

- <https://signpath.org/> (programme overview)
- <https://signpath.org/terms> (conditions of the free OSS subscription; the
  page says its code of conduct is "still in a draft version")
- <https://docs.signpath.io/trusted-build-systems/github> (GitHub Actions
  integration)
- <https://signpath.org/apply> (application form; the page text that could be
  read holds no criteria beyond those of the terms)

## What the programme offers

- A free SignPath.io subscription and an Authenticode code signing
  certificate whose private key lives in an HSM operated by SignPath.
- **The certificate is issued to "SignPath Foundation"**, not to the project
  or its maintainer: Windows shows SignPath Foundation as the publisher. The
  Foundation vouches that the binary is an automated build of the public
  repository.
- Acceptance is not guaranteed ("We're under no obligation to accept your
  project"), and the Foundation may pause or end the subscription, or revoke
  the certificate, without prior notice if the rules are broken.

## Conditions, and where LockNote stands

| Condition (signpath.org/terms) | LockNote today |
|---|---|
| OSI-approved licence, no commercial dual licensing of any component | GPL-3.0-or-later (`LICENSE`). **To verify**: no other edition of the same code is sold under another licence. |
| No proprietary component (system libraries allowed) | Rust crates from crates.io and the swap helper built from this repository. **To verify**: the licence of every crate in `Cargo.lock` (no licence audit runs today). |
| No malware / potentially unwanted programs; no feature designed to find or exploit vulnerabilities | Encrypted notepad. The password generator, TOTP and SSH key features are not exploitation tools; **To verify** that the steganography feature raises no question. |
| Actively maintained, already released in the form to be signed | Yes: GitHub releases of `LockNote-windows-x64.zip` (2.2.0 on 2026-11-28). |
| Functionality described on the download page | `README.md` / `README.fr.md` and the release notes. |
| The signing team is the development team; only artifacts built from its own source | Single maintainer; the exe is built from this repository. |
| Verifiable builds; for open source, every job before the signing request on GitHub-hosted runners | `release.yml` builds on `windows-latest` (GitHub-hosted). |
| MFA for every team member on SignPath and on the source repository | **To do** on the SignPath account; **To verify** on GitHub. |
| Roles: authors, reviewers (every change from a non-committer is reviewed), approvers (every signing request approved by a trusted member); manual approval for every release | One person holds all roles. Each release needs a manual approval in SignPath (a new step, see below). |
| Privacy: software that sends data to unspecified systems describes it in a privacy policy, shows it at install and lets it be disabled | LockNote only reaches the network when the user asks: `help_ops::on_check_updates` is the only caller of `updater::check_for_update` (GitHub API of `ctardy/LockNote`, then the release download). The project page must still carry the privacy statement below. |
| No change of the system configuration without warning; uninstall provided when there is an installer | No installer (a zip with one exe). LockNote writes to `%LOCALAPPDATA%\LockNote` and rewrites its own exe on save; **To verify** whether the Foundation wants this stated. |
| A code signing policy on the project's home page | **To do**: a section of `README.md` (the home page of the repository; `Cargo.toml` `homepage` points to it). |
| File metadata (product name, product version) set and enforced by SignPath file metadata restrictions | `build.rs` sets `ProductName = "LockNote"`; the version comes from `Cargo.toml`. **To verify**: how the per-release version fits the restriction (the terms page asks for the product version to be "set to the same value in each build"). Note `CompanyName = "uitguard.com"` in `build.rs`, while the signature would name SignPath Foundation. |

Text the home page would need (wording required by the terms, to copy from
signpath.org/terms when applying, **To verify** word for word):

- "Free code signing provided by SignPath.io, certificate by SignPath
  Foundation."
- The team roles (committers and reviewers, approvers) with their members.
- Privacy: "This program will not transfer any information to other networked
  systems unless specifically requested by the user or the person installing
  or operating it." (or a link to a privacy policy).

## Steps for the maintainer

1. Read the current terms and code of conduct on signpath.org (they were a
   draft on 2026-11-28) and check every **To verify** item above.
2. Add the code signing policy section to `README.md` (and `README.fr.md`).
3. Apply on <https://signpath.org/apply> for `ctardy/LockNote`.
4. Once accepted: enable MFA on SignPath; in the SignPath organization, add
   the predefined "GitHub.com" trusted build system and link it to the
   project; install the SignPath GitHub App on the repository; create the
   artifact configuration (a `<zip-file>` root holding `LockNote.exe`, with
   the product name and version restrictions) and the release signing policy
   (manual approval).
5. Create a SignPath API token for a user with submitter rights and store it
   as the repository secret `SIGNPATH_API_TOKEN`; note the organization id and
   the project, signing policy and artifact configuration slugs.
6. Change `release.yml` (below) in a commit of its own, run it on a test tag
   first, then check the signature of the downloaded exe
   (`Get-AuthenticodeSignature`).
7. After the switch: remove the Azure secrets and end the Azure Artifact
   Signing subscription, or keep them until the first SignPath release is out.

## Changes `release.yml` would need (not applied)

The `Sign executables` step (`azure/artifact-signing-action`) would be
replaced by an upload and a signing request; the following steps
(Authenticode check, package, `SHA256SUMS.txt` and its Ed25519 signature)
would read the signed exe from the downloaded folder. Sketch, from the
SignPath GitHub documentation:

```yaml
      - name: Upload unsigned exe
        id: upload-unsigned
        uses: actions/upload-artifact@v7
        with:
          name: LockNote-unsigned
          path: build/LockNote.exe

      - name: Sign with SignPath
        uses: signpath/github-action-submit-signing-request@v3
        with:
          api-token: ${{ secrets.SIGNPATH_API_TOKEN }}
          organization-id: <SignPath organization id>
          project-slug: <project slug>
          signing-policy-slug: <release signing policy slug>
          artifact-configuration-slug: <artifact configuration slug>
          github-artifact-id: ${{ steps.upload-unsigned.outputs.artifact-id }}
          wait-for-completion: true
          output-artifact-directory: build-signed
```

Points to settle when doing it:

- `upload-artifact` zips by default, so the artifact configuration root must
  be `<zip-file>`; with `archive: false` the action needs
  `skip-decompress: true`. The docs mention a known issue: `upload-artifact`
  fails if a file with the same name was already uploaded in the run.
- The job's `permissions` stay read-only (`contents: read`); a private
  repository without the GitHub App would also need `actions: read` (not the
  case here: the repository is public).
- `wait-for-completion: true` blocks the job until the manual approval in
  SignPath; **To verify**: the action's timeout and what happens to the run
  when nobody approves.
- The Authenticode check step stays as it is (it guards both providers).
- Every job before the signing request must stay on GitHub-hosted runners.

## Comparison with Azure Artifact Signing (current)

| | Azure Artifact Signing (today) | SignPath Foundation |
|---|---|---|
| Publisher shown by Windows | The identity validated for the Azure account (**To verify** with `Get-AuthenticodeSignature` on a released exe) | "SignPath Foundation" |
| Cost | Monthly Azure subscription (**To verify** the current price in the Azure portal) | Free for accepted OSS projects |
| Who decides | The maintainer, within the Azure terms | SignPath Foundation: acceptance not guaranteed, may pause, end or revoke without notice |
| Release flow | Fully automatic on tag | One manual approval per release in SignPath |
| Requirements on the project | Identity validation with Microsoft | The conditions above: code signing policy and roles on the home page, privacy statement, MFA, metadata restrictions, OSS-only components |
| Key storage | Microsoft-managed (short-lived certificates, **To verify**) | SignPath HSM |
| Secrets in the repository | Six Azure secrets (`AZURE_*`, `TRUSTED_SIGNING_*`) | `SIGNPATH_API_TOKEN` (plus ids and slugs, not secret) |
| Link to the source | None stated by the certificate | The Foundation vouches that the binary was built from the public repository |
| SmartScreen reputation | Builds on the current signer's history | **To verify**: a change of publisher may reset the reputation the current signer has gathered |

What does not change with either provider: the Ed25519 signature of
`SHA256SUMS.txt`, which the updater checks (`RELEASE_PUBLIC_KEY`), is
independent of Authenticode. **To verify** for both: how Windows treats the
Authenticode signature once LockNote has appended an encrypted note to its own
exe (the note is written after the signed image).

## Recommendation

Keep Azure Artifact Signing for now, and apply to the SignPath Foundation only
if the monthly cost or the dependency on an Azure account becomes the main
concern. Reasons:

- The current chain works and is automatic; SignPath adds a manual approval
  per release and conditions to keep (home page policy, roles, metadata),
  for a saving that depends on the Azure price (**To verify**).
- SignPath would show "SignPath Foundation" as the publisher and could pause
  or revoke the subscription without notice; a revoked certificate would
  break the signature check of the release workflow until another provider is
  set up.
- Its strong point is the statement that the binary comes from the public
  repository, which suits an open source security tool. If the maintainer
  wants it, the first step costs nothing and changes no code: check the
  **To verify** items, then add the code signing policy section to
  `README.md` and apply.
