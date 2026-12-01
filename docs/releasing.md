# Releasing winquote

Releases are published by `.github/workflows/release.yml` with crates.io
[Trusted Publishing](https://crates.io/docs/trusted-publishing): pushing a tag
`vX.Y.Z` makes the workflow exchange a GitHub OIDC token for a short-lived
crates.io token and run `cargo publish`. No crates.io token is stored in the
repository.

## Steps

1. In a pull request, set `version` in `Cargo.toml` to `X.Y.Z`, add a
   `## [X.Y.Z] - YYYY-MM-DD` section to `CHANGELOG.md` (moving the entries
   collected under `## [Unreleased]`, if any), and check that
   `cargo publish -p winquote --dry-run` passes. Merge it.
2. Tag the merge commit on `main` and push the tag:

   ```sh
   git fetch origin
   git tag -a vX.Y.Z -m "winquote X.Y.Z" origin/main
   git push origin vX.Y.Z
   ```

3. The workflow checks that the tag is on `main`, equals `v` followed by
   `version` in `Cargo.toml`, and has a dated section in `CHANGELOG.md`. It
   then publishes the crate and creates the GitHub release with that section
   as the notes.

Re-running the workflow is safe: it skips `cargo publish` when the crates.io
index already lists the version, and skips the GitHub release when it exists.

## One-time setup

- crates.io lets a crate use Trusted Publishing only once it exists, so 0.1.0
  is published by hand with `cargo publish -p winquote` and an API token.
  Pushing `v0.1.0` afterwards only creates the GitHub release.
- In the crate's settings on crates.io, add a trusted publisher for GitHub:
  owner `pollenjp`, repository `winquote`, workflow `release.yml`,
  environment `release`.
- GitHub creates the `release` environment on the first run if it does not
  exist yet. Its deployment rules can be limited to tags matching `v*` in the
  repository settings.
