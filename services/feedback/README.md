# In-app feedback

All build channels share one relay. Users open **Send feedback** in the sidebar
or **Settings → About**. The form asks before posting a **public GitHub issue**,
even for private alpha testers. It sends the category, title, description,
Elaris version and OS, but no URLs, logs, cookies, profile IDs or attachments.
Aris can submit suggestions without a version or OS. Bugs still require both.
Drafts stay in memory. Private and mini windows have no form. The Worker switch
controls posting for all clients, including development builds.

## 1. Create the GitHub App

In the Elaris organisation's **Settings → Developer settings → GitHub Apps**,
create a private app named **Elaris Feedback**. Set its homepage to
`https://www.elarisbrowser.com`, turn off webhooks and grant repository
**Issues: Read and write**. Choose **Only on this account**, then install it
on **only** `obliqueco/elaris`.

- Copy the numeric **App ID** from the app settings.
- Open the app's installation settings and copy the final number in its URL.
  That is the **Installation ID**.
- Get the **Repository ID** with `gh api repos/obliqueco/elaris --jq .id`.
- Generate a private key. Keep the downloaded PEM outside the checkout.

## 2. Configure the Worker

From the Elaris checkout containing this change, using Node.js and access to
the Cloudflare account with the `theoslater1.workers.dev` subdomain. This does
not change the Vercel site or DNS:

```sh
cd services/feedback
node --test worker.test.mjs
npx wrangler login
npx wrangler deploy --var FEEDBACK_ENABLED:0
```

Use the disabled override only for initial provisioning. In the same directory, add the credentials
as Cloudflare Worker secrets, not GitHub Actions secrets. Update the PEM path
in the fourth command to the actual file.

```sh
npx wrangler secret put GITHUB_APP_ID
npx wrangler secret put GITHUB_INSTALLATION_ID
npx wrangler secret put GITHUB_REPOSITORY_ID
npx wrangler secret put GITHUB_APP_PRIVATE_KEY < "$HOME/Downloads/your-app.private-key.pem"
openssl rand -hex 32 | npx wrangler secret put FEEDBACK_RATE_KEY
```

`curl -i -X POST https://elaris-feedback.theoslater1.workers.dev/v1/report` should return
HTTP 503 with `{"error":"unavailable"}` while disabled. Do not put the key in
Git, shell arguments, the app binary or chat.

## 3. Enable and test

Run `npx wrangler deploy` to apply the enabled configuration in `wrangler.toml`. Test with a
build containing the change.
Submit one clearly labelled test report, open the returned GitHub issue link,
verify that the GitHub App posted it, then close the issue. Also check keyboard
navigation, cancellation and the hidden button in private windows on macOS
and Linux.

Set `FEEDBACK_ENABLED = "0"` in `wrangler.toml` and deploy to pause submissions without rebuilding
the browser. A timeout can occur after GitHub has created an issue; check
GitHub before retrying.

The endpoint is public. It allows eight reports per source per UTC hour and
60 per UTC day total. It keeps keyed source digests for rate limiting and does
not log request bodies. If the public limit is routinely exhausted, pause
submissions and add an abuse challenge before increasing it.
