# Elaris Shields

Open **Settings → Privacy & security → Elaris Shields** in a regular window.
Standard enables Ads and Trackers. Ads combines EasyList with uBlock Origin,
Brave and URLhaus filters. Trackers combines EasyPrivacy with uBlock Origin
and Peter Lowe’s list. Both groups share uBlock Quick Fixes and Unbreak.
Cookie Notices and Annoyances pair their Fanboy lists with the corresponding
uBlock Origin filters. You can also add EasyList Germany, Liste FR or EasyList Spanish as
needed. Aggressive keeps your selections and adds Fanboy Social and AdGuard
URL Tracking. These extra lists cost more memory and may break sites.
Subscription lists take effect after download. Reload an already open page
after changing filters.

With **Trackers** enabled, [bundled rules](../crates/elaris-core/src/shields/privacy.txt)
block known third-party requests even before the first download. These include
[Fingerprint](https://docs.fingerprint.com/docs/protecting-the-javascript-agent-from-adblockers)
and [ThumbmarkJS](https://docs.thumbmarkjs.com/configuration/content-security-policy)
endpoints and selected CDN scripts for FingerprintJS, ThumbmarkJS, ClientJS
and [get-browser-fingerprint](https://github.com/damianobarbati/get-browser-fingerprint#cdn).
Sites that use these scripts for fraud checks may need a site exception.
The rules leave browser APIs unchanged. Sites can still run inline, self-hosted
or repackaged fingerprinting code or proxy requests through their own domain.

## For one site

Open the Site Control Center, then **Elaris Shields**. A permanent exception
applies to the exact host, not its subdomains. Remove it here or in Settings.
Pausing reloads the page and only changes this session; resume without editing
the permanent exceptions. Private windows inherit the profile's filters but
cannot edit them. Their pauses are separate and temporary.

When a space shows a page of another profile, these controls act on the page's
own profile. **Settings and rules** and a picked element open in a space of that
profile, so picking needs one in the window.

- The count is native blocked requests for the current page, including repeated
  requests to one host. It is not a count of ads, cosmetic matches, URL rewrites
  or unique hosts. A missing snapshot is not a zero. The panel polls while open.
- **Log blocked hosts** records subsequent blocks in memory for this view:
  resource type and host, never path, query or page URL. It holds up to 32
  entries and shows the latest four. Turning it off or navigating clears it.
  It is off by default and unavailable in private windows.
- **Block an element…** lets you click an element on a normal web page. Review
  the host-scoped CSS rule in the editor before saving. Escape cancels selection.
  The picker uses the inspector's node information, not page JavaScript.
  Dynamic layouts may invalidate a selector. Delete its line to undo the rule.

## Lists and rules

Use an HTTP(S) subscription, a local UTF-8 file (copied, not watched), or the
manual rule editor. Prefer HTTPS and trusted publishers: a list can change
which resources a site loads. Publishers receive ordinary download requests,
not your browser cookies or the pages you visit. Subscription URLs are stored
in the profile; do not put secrets in them. Credentials, HTTPS downgrades and
non-web schemes are rejected. **Remove** deletes a custom source.

Local imports and manual saves report the first unsupported line. Downloaded
lists omit unsupported rules and report omissions in Settings. Unknown options
are not stripped to make a broader match. There is **no scriptlet execution**:
the pinned engine has no vetted scriptlet pipeline. Only registered local
replacement resources are accepted. See [syntax and measurements](shields-syntax.md)
for the network, CSS and redirect subset, limitations and offline benchmark.

## Ownership and migration

- [Configuration](configuration.md#elaris-shields) stays in the profile's
  `config.toml`. Existing list switches and manual rules keep their keys.
  The first regular start of the default profile copies usable cached lists
  and enabled custom sources from Ladybird's `config/Settings.json` and
  `data/ContentBlocking/Lists`. Originals are not removed. Other profiles do
  not import that data. A private-only start reads the Elaris cache without
  migration or network updates.
- A worker per profile in `src/shields` loads saved rules before engine startup,
  then checks enabled subscriptions on startup and hourly, refreshing copies
  at least 24 hours old. **Update now** bypasses the age check. Fetching and
  validation do not run on the UI thread. A failed download or unusable response
  leaves the last good copy intact. Each source is replaced atomically in
  `Shields/` under the profile application directory. Limits: 64 MiB per list,
  128 MiB of cached rules per profile, 64 custom sources and 4 MiB of manual rules.
- Elaris publishes a shared rules snapshot, switch and exceptions to the
  owning engine context. A different engine can consume that policy without
  implementing the updater. The [Ladybird adapter](../bridge/README.md) disables
  the global loader and timer, binds snapshots to browsing sessions and uses
  Ladybird's existing adblock-rust matcher in native loaders and WebContent.
  There is no second request matcher or per-request round trip to Elaris.
  A changed snapshot still incurs native compilation in the engine and
  renderer processes; a switch or site change does not rebuild the rules.
  UI-only builds do not download or apply lists.
