# Passkeys

Status of WebAuthn support, what Apple requires for iCloud Keychain passkeys, and the open work. Written from
reading the code on 2026-12-07; none of the follow-up work below has been built or tested.

## How passkeys work today

| Layer | Where | Role |
| --- | --- | --- |
| UI bridge | `bridge/src/passkey/passkey_prompter.*` | Turns Ladybird's passkey steps (choice, security key and QR code, PIN, message, success) into JSON for the Elaris UI. Touches no OS passkey API. |
| Success | `bridge/patches/passkey-ceremony-succeeded.patch` | Ladybird's dismissal does not say how a ceremony ended; this patch reports a success so the sheet can show it. |
| Sheet | `src/ui/passkey_prompt/` | The modal sheet over the page. Its motion follows the engine's events (see below). |
| macOS backend | `vendor/ladybird/Libraries/LibWebView/PlatformAuthenticatorBackendMacOS.mm` | Stores **Ladybird's own** passkeys as generic-password keychain items (service "Ladybird Passkeys"). Touch ID or password through `LAContext`. |
| Linux backend | `vendor/ladybird/Libraries/LibWebView/PlatformAuthenticatorBackendLinux.cpp` | Not reviewed yet. |
| Phone / QR code | Hub helper | Has the Bluetooth entitlement (`signing.py` `DEVICE_GRANTS`). |

These passkeys are browser-local: they do not sync, and iCloud Keychain, Safari and other browsers cannot see them.
They need **no permission from Apple**.

## What the sheet shows, and which event drives it

| Engine event | Sheet |
| --- | --- |
| A step arrives | Scales up from 94 % on a slightly bouncy spring over a dimmed page. |
| Phone `connecting` / `waiting_for_user` | The QR code fades away and a turning ring takes its place; the sheet shrinks to fit. |
| Bluetooth off, not allowed, or missing | The QR code gives way to the security key, with the reason in the danger colour. |
| `on_passkey_ceremony_succeeded` (patch) | The ring closes clockwise, a check draws inside it, and the sheet leaves after 1.5 s. |
| Dismissal, cancel, timeout, page abort | The sheet scales down and fades, with no success shown. |

A success shows only for a step that is still up when it comes: the security key, phone and account-choice paths.
The platform's own Touch ID prompt and a browser PIN dismiss the sheet before the credential exists, so they show no
check. Reduce Motion draws the ring and check whole and holds the turning ring still.

`ELARIS_PASSKEY_SHOTS=<dir> cargo test --locked passkey_screenshots -- --ignored` renders every step and the motion
frame by frame, light and dark.

## Apple: what needs approval

| Goal | Apple approval? |
| --- | --- |
| Browser-local passkeys (today) | No |
| Passkeys in the user's iCloud Keychain, and the system Touch ID passkey sheet | **Yes** |
| Saved passwords / Apple Passwords autofill | See [Apple Passwords on macOS](#apple-passwords-on-macos) for the separate requirements for login forms. |

For iCloud Keychain passkeys a third-party browser uses AuthenticationServices
(`ASAuthorizationWebBrowserPublicKeyCredentialManager`, macOS 13.3+), which requires:

- The restricted entitlement `com.apple.developer.web-browser.public-key-credential`, requested from Apple and granted
  per team and app ID. Approval is not instant.
- A signed build provisioned for that entitlement. Elaris has yet to verify the signing setup.
- The user's one-time "allow this browser to use passkeys" prompt.

Apple’s [browser entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.web-browser.public-key-credential)
covers passkeys and security keys. The [user authorization flow](https://developer.apple.com/documentation/authenticationservices/authenticating-people-by-using-passkeys-in-browser-apps)
controls access to passkeys. Neither grants access to saved site passwords.

## Apple Passwords on macOS

Elaris has no built-in way to suggest, fill, save or update Apple Passwords logins on web forms.
The Touch ID prompt for a Ladybird passkey authenticates that passkey operation only.

- The [AutoFill Credential Provider entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.authentication-services.autofill-credential-provider)
  lets a password manager supply credentials to other apps. It gives a browser no access to Apple Passwords.
- [Shared Web Credentials](https://developer.apple.com/documentation/security/shared-web-credentials) requires cooperation
  between an app and each [associated website](https://developer.apple.com/documentation/xcode/supporting-associated-domains).
  It cannot cover arbitrary sites visited in Elaris.
- Apple lists [saving or updating a password](https://developer.apple.com/documentation/authenticationservices/ascredentialdatamanager/save%28password:for:title:anchor:%29)
  for Mac Catalyst 26.2 and later, but omits native macOS. Elaris is a native macOS app.

Apple publishes [iCloud Passwords for Firefox](https://addons.mozilla.org/en-US/firefox/addon/icloud-passwords/)
for macOS Sonoma 14 and later. Elaris declares [macOS 14.4](../packaging/macos/Info.plist) as its minimum.
The [prebuilt Ladybird runtime](../SETUP.md) requires macOS 26 or later.
The extension needs Apple's native messaging host. Compatibility with Elaris remains unverified,
including host authorization, user consent, filling a login and saving changes back to Apple Passwords.

## Testing

`benchmarks/pages/passkeys.html` times `create()` and `get()` and shows feature support. Serve it over localhost (see
`benchmarks/README.md`); `file://` pages get an opaque origin and fail with
`NotAllowedError: An opaque origin cannot use public key credentials`.

## TODO

- [ ] Fix or explain the opaque-origin error seen when running the benchmark. Confirm it was `file://`, and that
      `http://localhost:8123/passkeys.html` shows `Origin: http://localhost:8123` in Elaris.
- [ ] Run the benchmark end to end on macOS and Linux against the existing backends. Not done yet.
- [ ] Request the `com.apple.developer.web-browser.public-key-credential` entitlement from Apple.
- [ ] Check whether Ladybird's `PlatformAuthenticatorBackend` interface can take a backend from `bridge/` without
      patching `vendor/ladybird`. This decides how large the next item is.
- [ ] Write an AuthenticationServices backend in `bridge/` (macOS only, behind the shared interface).
- [ ] Allow the new entitlement in `packaging/macos/signing.py` for the main app binary only, with a check that no
      other binary carries it.
- [ ] Review the Linux backend (keyring, locked-keyring handling) and note its limits here.

## FIXME

- Upstream FIXME in `PlatformAuthenticatorBackendMacOS.mm`: private keys are kept as exportable keychain data, not
  non-exportable or Secure Enclave keys tied to user verification. Needs the data protection keychain, so a build signed
  with the entitlements for it. Vendored: track it, do not edit it.
- `signing.py` rejects every entitlement outside `ENTITLEMENTS_ALLOWED` and the per-helper device grants. It must change
  deliberately before the passkey entitlement can ship.

## Spaces and shared credential services

Choosing **Separate Profile** or deleting a Space leaves platform passkeys intact. Elaris has no password manager of its own. Passport holds membership data.

**Requests and answers stay with their view.** A passkey step is created by the `PasskeyPrompter` of the view whose page asked. Its step numbers belong to that view, a step that is replaced is answered with nothing, and the prompter abandons its step when its view goes away, and an answer must carry the number of the step now showing. On the Rust side every answer is a `ViewCommand` for one tab, and the engine host drops a command for a tab of another profile before it is queued. `prompt_replies_stay_with_the_profile_that_owns_the_view` checks passkey, permission, dialog, picker and external-link answers from the wrong profile (and the owner's own as a positive control). Permission answers also check the live document and decision generation (see `browsing-contexts.md`).

**Spaces share credentials.** The operating system provides the same credential services to all Spaces under one operating system account.

| Service | What is shared |
|---|---|
| macOS keychain, service "Ladybird Passkeys" | Ladybird keys each item by credential. A site should see the same passkeys across Spaces after Touch ID or password confirmation. This remains unverified on a real keychain. |
| Linux Secret Service | The backend stores through the user's keyring. Reading it showed no profile component in what it stores or looks up. |
| Security keys and phones | Hardware and paired devices, not Elaris state. |
| iCloud Keychain, system password managers | Not used by Elaris. |

Elaris does not copy credentials or isolate them by Space. Access to platform passkeys in private windows remains unverified.
