# Releasing

GitHub Actions builds the binaries. The maintainer publishes them by hand, from their own machine, with two-factor authentication. No npm or crates.io token is stored in the repository, and nothing reaches a registry without the maintainer approving it in the browser.

## Steps

1. **Bump the version.** Update `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, run `node npm/scripts/set-version.mjs` so the npm package gets the same version, and add a section to `CHANGELOG.md`. Merge that through a pull request.

2. **Tag the merge commit.**
   ```bash
   git checkout main && git pull
   git tag v0.2.0 && git push origin v0.2.0
   ```

3. **Let CI build.** The **Release** workflow builds the binaries for macOS (arm64, x64) and Linux (x64, arm64), then waits. Approve the `release` environment on the run's page; it creates the GitHub release with the binaries attached.

4. **Publish.** With the tag checked out and the run finished:
   ```bash
   git checkout v0.2.0
   scripts/publish.sh
   ```
   The script downloads the binaries that run built, then publishes the four platform packages, the main `yourturn` package and the crate. npm asks you to approve each upload in the browser. For crates.io you need to be logged in (`cargo login`, with a token that has the `publish-update` scope).

   It skips whatever is already published, so if it stops halfway, run it again.

5. **Check.** `npm view yourturn version` and the crates.io page should show the new version. Install it somewhere and run `yourturn test`.

To check that everything still builds without releasing, start the Release workflow by hand ("Run workflow"). It stops after the build.

## Why not publish from CI

npm and crates.io both support publishing straight from GitHub Actions. This project chooses not to: a release should need a person, a second factor and a deliberate command. CI still does the building, so the published binaries come from the tagged commit, not from a laptop.
