# Ladybird security maintenance

This process keeps the pinned engine current without turning routine maintenance into a fork. It applies to
`vendor/ladybird` and Elaris's small integration patches in `bridge/patches/`.

## Pin policy

Use the exact commit of the latest official Ladybird release (currently an alpha) for routine
engine updates. Open a dedicated PR so the release tag, source pin, integration patch changes,
and test results can be reviewed together. Compare with master for upcoming changes; don't
advance the pin to an arbitrary master commit. If an urgent security fix is unavailable in a
tagged release, review and document a targeted backport separately.

## Existing synchronization

The weekly **Ladybird patches** workflow runs `./elaris patches check --upstream`. It detects patches that conflict
with upstream master; it does not check advisories, audit dependency changes, or establish that an engine update is
safe. Before proposing a pin change, use `./elaris patches check --ref <commit>` for the candidate and review each
conflict or fuzzy application. `./elaris patches refresh` is only for patches that have been reviewed and still express
the intended Elaris behavior.

`./elaris engine status` reports the source pin and the local build status. Release workflows record both the Elaris
commit and exact Ladybird commit in `BUILD-INFO.txt`; keep that file with every release artifact.

## Review cadence and records

- Check Ladybird's private security advisories and supported release branch at least weekly, alongside the existing
  patch workflow. Review new upstream security fixes and changes touching WebContent IPC, process sandboxes, TLS,
  permissions, storage, local files, cookies, credentials, `vcpkg.json`, and `Cargo.lock`.
- Once a month, compare the current pin with upstream master and the latest supported release branch. Record the
  candidate hashes, advisory or fix identifiers, dependency changes, patch applicability, affected Elaris releases,
  validation results, and the decision to update or defer in the Elaris security issue or release record.
- Map an upstream fix to Elaris builds by comparing the Ladybird hash in each artifact's `BUILD-INFO.txt` with the
  upstream fix commit and its affected range. Record all affected Elaris release tags and the first fixed Elaris tag.
- Keep embargoed details in private issue tracking until the upstream disclosure date. Public release notes should
  identify the fixed versions and affected versions without disclosing an unpatched exploit.

## Priority and response

- **Critical:** sandbox escape, remote code execution, same-origin or cross-site isolation bypass, or unauthorized
  access to local files, credentials, cookies, permissions, or profile data. Stop promoting affected builds, start a
  private triage immediately, and prepare an emergency fixed release as soon as a validated patch is available.
- **High:** a reliable denial of service or a boundary flaw with a constrained impact. Triage within one working day
  and schedule a fix for the next patch release; escalate if it affects private data or the browser's privileged
  processes.
- **Other security fixes:** include the fix in the next monthly engine review and record why deferring it is safe.

If the fix is not yet in upstream, carry the smallest reviewed patch in Elaris's integration layer or ask upstream to
land it. Do not claim that a pin bump fixes an issue unless the relevant behavior and regression coverage were reviewed.

## Update and validation

For each candidate pin:

1. Review the exact upstream commits and dependency manifests since the current pin. Check the Ladybird security policy
   and affected release branch, then identify Elaris artifacts that contain the affected revision.
2. Run `./elaris patches check --ref <commit>`. Resolve and review conflicts; do not silently drop an Elaris patch.
3. Update the submodule pin in its own focused change. Run the locked Rust format, check, Clippy and test commands,
   the bridge's C++ formatting and warning-as-error build, and targeted headless engine security tests. Rebuild the
   engine only when the pin or native engine inputs changed.
4. Record the tested Elaris commit, engine hash, platform, test commands, remaining limitations, and patch decision in
   the public-beta gate register. The release artifact's `BUILD-INFO.txt` must identify the same engine hash.

## Emergency browser releases and manual installation

Elaris has no signed automatic updater yet. Until one is available, security fixes ship as a new version through the
existing Release workflow and users install the release manually as described in [release.md](release.md). For a
critical issue, cut a patch version from `main`, include the fixed Ladybird revision in `BUILD-INFO.txt`, run the
targeted security suite and packaging smoke tests, and publish the signed/notarized macOS artifact with its checksum.
The release notes must say which versions are affected, which version fixes the issue, and that users should update.
Do not distribute Linux artifacts until the Linux runtime gate is passed; publish them only with the same tested pin
and release notes.

The current weekly workflow is a useful synchronization signal, but it is not a security review. A security owner must
complete the cadence above before each beta candidate and after an upstream advisory.
