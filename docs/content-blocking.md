# Elaris Shields

Open **Settings → Privacy & security → Elaris Shields** in a regular window.
Standard enables Ads and Trackers by default. With **Ads** on under **What to
block**, choose EasyList, uBlock Origin, Brave or URLhaus under **Ad filter
sources**. These are filter lists, not different blocking engines. The switches
show your choices; the counts show lists loaded from saved copies. Turning Ads
off or updating the lists keeps your choices. **Restore Combined** selects all
four sources again.

Trackers combines EasyPrivacy with uBlock Origin and Peter Lowe’s list.
It still uses uBlock Privacy, Quick Fixes and Unbreak if you turn off uBlock
Origin for Ads. When both groups need Quick Fixes and Unbreak, Shields loads
each list once.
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
The rules leave browser APIs unchanged. Sites can still run inline, self-hosted
or repackaged fingerprinting code or proxy requests through their own domain.

With **Trackers** on, Standard [allows specific requests](../crates/elaris-core/src/shields/payments.txt)
for [Stripe](https://docs.stripe.com/risk/fraud/advanced-fraud-detection)
device checks, event batches from Stripe payment forms and two
[PayPal FraudNet](https://developer.paypal.com/pay-upon-invoice/fraudnet) images.
These services can receive device and activity data wherever a merchant loads
them, even before checkout. Aggressive omits these exceptions. An `important`
blocking rule takes precedence in either mode. If a checkout uses a different
fingerprinting service, you may still need to pause Shields for that site.

## For one site

Open the Site Control Center, then **Elaris Shields**. A permanent exception
applies to the exact host, not its subdomains. Remove it here or in Settings.
Pausing reloads the page and only changes this session; resume without editing
the permanent exceptions. Private windows inherit the filters of the Space they opened from and
cannot edit them. Their pauses are separate and temporary.

Shields follows the tab when you move it. **Settings and rules** and the element
picker need a Space that shares the page's history. If none exists, choose
**Make a Space** under [Containers](browsing-contexts.md#manage-spaces).

- When Shields blocked something on a page that loaded, the Site Control Center
  shows **Page not working? Try disabling Shields**. It pauses Shields for the
  site in this session and reloads, like **Pause until restart**. It is not shown
  on error pages: the engine doesn't say why a page failed to load.
- The count is native blocked requests for the current page, including repeated
  requests to one host. It is not a count of ads, cosmetic matches, URL rewrites
  or unique hosts. A missing snapshot is not a zero. The panel polls while open.
- **Log blocked hosts** records subsequent blocks in memory for this view:
  resource type and host, never path, query or page URL. It holds up to 32
  entries and shows the latest four. Turning it off or navigating clears it.
  It is off by default and unavailable in private windows.
- **Hide an element…** or **Ctrl+Shift+X** (**Command+Shift+X** on macOS)
  starts the picker with Shields on and Developer Tools closed. Click a
  highlighted item, adjust the selection with **Larger** or **Smaller**, then
  choose **Hide**. The picker stays on for the next element until Escape.
  Rules made in a private window last until your private windows close.
  Reassign `zap_element` in Keyboard Shortcuts.
- **Undo** reverses the saved change. While the notice is in front and the
  page has focus, Ctrl+Z or Command+Z also works until you edit the page,
  including while the picker waits for the next element.
  Later, choose **Restore hidden elements…** or remove the rule under
  **Custom filter rules → Edit Rules…**. If filters changed in another window or on disk, Elaris refuses
  the stale edit. Reload the configuration before trying again.

## Lists and rules

Use an HTTP(S) subscription, a local UTF-8 file (copied, not watched), or the
manual rule editor. Prefer HTTPS and trusted publishers: a list can change
which resources a site loads. Publishers receive ordinary download requests,
not your browser cookies or the pages you visit. Elaris saves subscription URLs on disk.
Keep secrets out of them. Credentials, HTTPS downgrades and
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
- A worker per profile in `src/shields` prepares saved rules while Ladybird starts,
  then checks enabled subscriptions on startup and hourly, refreshing copies
  at least 24 hours old. **Update Now** bypasses the age check. Fetching and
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
  The browser waits for each profile’s first policy before opening its pages.
  The worker reuses an authenticated compiled snapshot for the same rules and
  Ladybird revision. On a miss it compiles the new rules while open pages keep
  their existing filters. Site switches and pauses reuse the current snapshot.
  Filters added in private windows stay in memory.
  UI-only builds do not download or apply lists.
