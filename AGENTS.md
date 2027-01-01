# Elaris

Elaris is a Rust browser for macOS and Linux. Use [SETUP.md](SETUP.md) for UI-only, native Ladybird and Docker builds.

## Task prompt

- **Objective** — What should change for the user, and what must keep working?
- **Deliverables** — Which behavior, files or findings should the task produce?
- **Acceptance criteria** — Which examples, tests or observations demonstrate success?

Example: “Fix keyboard focus after closing the active tab. Include a regression test. With two tabs open, close one with the keyboard and verify the remaining tab accepts keyboard input without a click.”

## Project constraints

- Never propose or implement AI features in Elaris, even behind a flag or as an opt-in. A future general-purpose CLI could let external tools use the browser, but all AI must stay outside it.
- Keep changes focused. Reuse Elaris UI components and tokens, separate browser state from rendering and isolate platform code under `src/platform/`.
- Keep default `cargo run` independent of Ladybird. Integrate the pinned upstream engine from Elaris. Leave vendor sources untouched and document any necessary minimal patches.
- Prefer the current checkout. If a worktree is necessary, reuse the main Ladybird build where possible.

## Keep the code lean

- Delete before you add. Remove code, options and docs that nothing uses instead of building around them.
- When you replace an API, move its callers and delete the old path in the same change.
- Comment only what the code can’t say: a non-obvious reason, a platform or Ladybird quirk, or a safety argument. Keep SPDX headers and `SAFETY` comments.
- Update the existing doc instead of adding another. Don’t commit plans, progress notes or review reports.

## Build and test

- For interface work, use `./elaris build --ui` or `./elaris run --ui`. For real pages, `./elaris build --fast` compiles against a current local or verified prebuilt Ladybird without launching. It stops if neither is available.
- After native changes, use `./elaris build --ladybird` for the engine and bridge or `./elaris build` for both engine and browser. Preserve warm caches; don't start with a clean build.
- Use `./elaris check --fast` while editing, then follow the acceptance table below. [CI selects jobs by changed paths](CONTRIBUTING.md#check-your-change); a skipped platform job is not a passing platform test.
- Load [`.agents/skills/verify-elaris/SKILL.md`](.agents/skills/verify-elaris/SKILL.md) to build, debug and verify changes, and update the matching feature map file under `.agents/skills/verify-elaris/features/` when you change a feature.
- In macOS window tests, the native Site Control Centre lives outside the browser tree. Use `site_controls::window_with_site_controls` in `src/app/tests/` to exercise its shared panel alongside the page.

## Commits, pushes and pull requests

- At the end of every task, commit the verified changes in logical groups before reporting completion. Make one Conventional Commit per focused change, including its tests. Leave unrelated work untouched, even if it is already staged.
- Use `feat` for features, `fix` for fixes and `docs` for documentation. Mark breaking changes with `!` or a `BREAKING CHANGE:` footer.
- Unless the user requests local-only work, push the verified commits to a task branch and open a pull request for review. Update the task's existing open PR instead of creating another. Check the full diff against the base branch first so unrelated commits stay out.
- Report the PR link, or explain what blocked publication. Never merge without approval.
- PRs are team policy, not a GitHub restriction. Target `main` for normal development, including work for 0.5.0. Permission to merge is not permission to tag or publish.
- Do not create `release/0.5.0` in advance. When the release owner pushes `v0.5.0` at the tested `main` commit, the [Release workflow](docs/release.md#cut-a-release) creates the branch. This automation applies only to that exact tag.
- Follow the [contributing guidelines](CONTRIBUTING.md#pull-request-volume-and-ai-assisted-work). Check for existing issues and PRs first. Never open duplicate PRs or split one fix into many PRs.

## Commit attribution

- Do not add AI agents, tools or bot accounts as authors, committers or `Co-authored-by` trailers. Preserve genuine human co-authors and any required attribution.
- Use the checkout’s configured Git identity without overriding it. If it is missing or is a bot identity, hand back the diff and let the maintainer commit it.
- Before pushing or squash-merging, check the affected commit messages and remove agent-generated attribution from new commits or the proposed squash message. Do not rewrite published history.

## Acceptance and delivery

Always include before-and-after proof in the PR and final handoff. Capture the baseline before editing. For a bug, show the reported failure. Repeat the same steps on the final change. State what changed, link the evidence and report the checks that prove it. For nonvisual work, show comparable test output, measurements or concrete examples. If evidence is missing, explain the blocker and mark the affected criterion unverified.

Upload screenshots and recordings directly to the PR with GitHub CLI (`gh pr create` or `gh pr edit`, repeating `--attach` for each file) or the GitHub attachment API. Never commit or push review media to any branch, including a dedicated media branch. Verify each attachment in the PR and reuse its URL in the final handoff. If an upload fails, check the existing PR and retry only missing files. Report any remaining blocker.

Apply every relevant row below. See [the contributor checks](CONTRIBUTING.md#check-your-change) for commands and platform coverage.

| Change | Evidence |
| --- | --- |
| Documentation or prompts only | Review the diff, validate references and check the instructions against a representative task. |
| Code | Run `./elaris check` and exercise changed behavior on macOS and Linux where available. |
| Visible UI | Record the same interaction before and after the change and link both videos, even for layout fixes. Match the platform, window size, scale and theme. Include [matching screenshots](docs/ui-design.md#screenshots-and-comparisons) for visual details and label headless or simulated input. |
| Ladybird bridge | Follow the [bridge test guide](bridge/README.md) and check the UI-only build. |
| Cargo manifests | Use TOML 1.0 dependency subtables or single-line inline tables. Run `cargo metadata --locked --no-deps --format-version 1`. |

Report the result, commits, checks run and any untested platforms or remaining blockers.
