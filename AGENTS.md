# Elaris

Elaris is a Rust browser for macOS and Linux. Use [SETUP.md](SETUP.md) for UI-only, native Ladybird and Docker builds.

## Task prompt

- **Objective** — What should change for the user, and what must keep working?
- **Deliverables** — Which behavior, files or findings should the task produce?
- **Acceptance criteria** — Which examples, tests or observations demonstrate success?

Example: “Fix keyboard focus after closing the active tab. Include a regression test. With two tabs open, close one with the keyboard and verify the remaining tab accepts keyboard input without a click.”

## Project constraints

- Keep changes focused. Reuse Elaris UI components and tokens, separate browser state from rendering and isolate platform code under `src/platform/`.
- Keep default `cargo run` independent of Ladybird. Integrate the pinned upstream engine from Elaris. Leave vendor sources untouched and document any necessary minimal patches.
- Prefer the current checkout. If a worktree is necessary, reuse the main Ladybird build where possible.

## Limit commits, pushes and pull requests

- Work on one requested task at a time. Leave unrelated changes alone. If you find more issues, summarize them instead of fixing, committing, pushing or opening PRs for them without a separate request.
- Prefer one commit per focused change. Use a small set of logical commits only when needed for review. Don't commit every edit or experiment, and don't push or open a PR unless asked.
- Follow the [contributing guidelines](CONTRIBUTING.md#pull-request-volume-and-ai-assisted-work). Check for existing issues and PRs first. Never open duplicate PRs or split one fix into many PRs.
- Open at most one focused PR at a time unless an upstream maintainer with write access explicitly approves a batch. If you cannot verify that authority, stop after one PR and wait for feedback. Write access to a fork does not count. This limit applies to the whole task, including any agents you delegate to.

## Commit attribution

- Do not add AI agents, tools or bot accounts as authors, committers or `Co-authored-by` trailers. Preserve genuine human co-authors and any required attribution.
- When explicitly authorized to commit, use the checkout’s configured Git identity without overriding it. If it is missing or is a bot identity, hand back the diff and let the maintainer commit it.
- Before pushing or squash-merging, check the affected commit messages and remove agent-generated attribution from new commits or the proposed squash message. Do not rewrite published history.

## Acceptance and delivery

Verify the requested outcome directly. For a bug, reproduce it and check the same case after the fix. Apply every relevant row below. See [the contributor checks](CONTRIBUTING.md#check-your-change) for commands and platform coverage.

| Change | Evidence |
| --- | --- |
| Documentation or prompts only | Review the diff, validate references and check the instructions against a representative task. |
| Code | Run `./elaris check` and exercise changed behavior on macOS and Linux where available. |
| Visible UI | Inspect the affected states in the app or gallery and compare captures when useful. |
| Ladybird bridge | Follow the [bridge test guide](bridge/README.md) and check the UI-only build. |
| Cargo manifests | Use TOML 1.0 dependency subtables or single-line inline tables. Run `cargo metadata --locked --no-deps --format-version 1`. |

Commit task changes in logical groups using Conventional Commits (`feat` for features, `fix` for fixes, `!` or a `BREAKING CHANGE:` footer for breaking changes). Report the result, checks run and any untested platforms or remaining blockers.
