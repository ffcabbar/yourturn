# Releasing

Releases are published by GitHub Actions with **trusted publishing**: npm and crates.io verify that the upload comes from this repository's `release.yml` workflow running in the `release` environment. No registry token is stored in the repository.

## A normal release

1. Update `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, run `node npm/scripts/set-version.mjs` so the npm package gets the same version, and add a section to `CHANGELOG.md`. Merge that through a pull request.
2. Tag the merge commit and push the tag:
   ```bash
   git tag v0.2.0 && git push origin v0.2.0
   ```
3. The **Release** workflow builds the binaries, then waits. Approve the `release` environment on the run's page.
4. It creates the GitHub release and publishes to npm and crates.io. If it fails halfway, run it again: each step skips what is already published.

To check that everything still builds without publishing anything, start the Release workflow by hand ("Run workflow"). It stops after the build.

## One-time setup

Version 0.1.0 was published this way on 2026-12-02. The trusted publishers below were then added for 0.1.1, the first release published by the workflow.

Trusted publishing is configured per package, and a package must exist before it can be configured. So the very first version is published by hand, once:

1. Start the Release workflow by hand and download its artifacts (`gh run download <run-id> --dir dist`).
2. Publish the four platform packages and then the main package with `npm publish --access public`, logged in with 2FA.
3. Publish the crate with `cargo publish`, using a crates.io API token on your own machine (`cargo login`). Revoke the token afterwards.

Then add the trusted publisher on each registry:

**npm** — for each of `yourturn`, `@yourturn/darwin-arm64`, `@yourturn/darwin-x64`, `@yourturn/linux-arm64`, `@yourturn/linux-x64`: package page → Settings → Trusted publishing → GitHub Actions.

| Field | Value |
|---|---|
| Organization or user | `ffcabbar` |
| Repository | `yourturn` |
| Workflow filename | `release.yml` |
| Environment name | `release` |

Allow `npm publish`. A new configuration expires if it is not used within two days, so add it shortly before the next release.

**crates.io** — crate page → Settings → Trusted Publishing → Add → GitHub.

| Field | Value |
|---|---|
| Repository owner | `ffcabbar` |
| Repository name | `yourturn` |
| Workflow filename | `release.yml` |
| Environment | `release` |

Adding a new platform package later means repeating the npm step for that package.
