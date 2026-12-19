# Elaris on Arch Linux

The proposed AUR name is `elaris-bin` (x86-64). The package uses the normal Linux
release tarball. It is not an AppImage and does not require FUSE. Pacman owns the
files; update through your usual AUR workflow, not through Elaris. Do not publish
a recipe or download link for a private alpha or a draft.

On Arch Linux, after publishing an immutable release, run from the repository root
(with `gh`, Python and Arch's `base-devel` installed):

```sh
gh api --paginate --slurp 'repos/elarisbrowser/elaris/releases?per_page=100' > releases.json
python3 packaging/linux/aur/prepare.py v0.1.0 releases.json aur-output
cd aur-output
makepkg --printsrcinfo > .SRCINFO
makepkg -si
```

Replace the example tag with the actual release tag. Only before the first public
stable release, use the real public beta tag and pass `--allow-initial-beta`.
Keep the same package name when promoting to stable. The generator refuses beta
as soon as any stable tag exists in the full release list. A release's GitHub
asset digest pins the exact tarball in the recipe; no metadata API lookup happens
during a user's build.

Before initial AUR publication, check the name again and test the actual package
on clean Arch x86-64 (launch, HTTPS, desktop entry, update, removal without
touching the profile). Inspect the browser and Ladybird helpers' dependencies on
that machine; a fixture cannot validate them. Publish only `PKGBUILD` and
`.SRCINFO` from the reviewed output, not the tarball. On the AUR branch, regenerate
`.SRCINFO` whenever the recipe changes. For a packaging-only revision, increment
`pkgrel` manually before regenerating `.SRCINFO`.

Run `bash packaging/linux/aur/test_package.sh` as a normal Arch user to verify
version ordering, checksum enforcement and package layout with a synthetic
release. The PR workflow runs the same check.
