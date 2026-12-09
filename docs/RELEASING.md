# Releasing

Two crates are published from this workspace, always in this order:

1. `rune-grammar` (the grammar library)
2. `code-runes` (the executor, CLI and MCP server; depends on `rune-grammar`)

Both share the workspace version in the root `Cargo.toml`. A release is a
`vX.Y.Z` tag on a commit where that version is `X.Y.Z`.

## Gate before any release

Run these locally (CI runs the same; on a private repository CI may not run
at all when Actions minutes are used up):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo +1.75 test --workspace --locked          # the declared rust-version
cargo publish --workspace --dry-run --locked   # needs cargo 1.90 or newer
cargo package --list -p rune-grammar
cargo package --list -p code-runes
```

`cargo publish --workspace --dry-run` packages both crates and builds
`code-runes` against the packaged `rune-grammar`, so it works before
`rune-grammar` exists on crates.io. Each package should hold only
`Cargo.toml`, `Cargo.lock`, `README.md`, the two licence files, `src/` and
`tests/` (plus the `.cargo_vcs_info.json` and `Cargo.toml.orig` that cargo
adds).

## Releases after the first: the publish workflow

`.github/workflows/publish.yml` publishes with crates.io Trusted Publishing:
GitHub's OIDC token is exchanged for a crates.io token that lives 30
minutes. No crates.io token is stored in the repository.

- Trigger: pushing a `vX.Y.Z` tag, or running the workflow by hand with
  `tag: vX.Y.Z`.
- It checks that both crates' versions equal the tag, skips any crate whose
  version is already on crates.io, packages what is left, and publishes
  `rune-grammar` before `code-runes`.
- It stops with an error if a crate does not exist on crates.io yet (see
  below).
- `verify_auth: true` only checks that crates.io issues a token to the
  workflow and publishes nothing: `gh workflow run publish.yml -f verify_auth=true`.

To release: bump `version` in the root `Cargo.toml` (and the
`rune-grammar` entry in `[workspace.dependencies]`, and
`plugin/.claude-plugin/plugin.json`), run the gate, commit, then tag and
push the tag.

## The first release needs the owner, once

Trusted Publishing cannot create a crate. crates.io's documentation lists
as a prerequisite that the crate "must already be published to crates.io
(initial publish requires an API token)", and the publish endpoint answers
a Trusted Publishing token for an unknown crate with "Trusted Publishing
tokens do not support creating new crates. Publish the crate manually,
first". A Trusted Publishing configuration is also set per crate, in the
crate's settings, which do not exist until the crate does.

So for 0.1.0 the owner of the crates.io account does this by hand:

1. Make sure the crates.io account has a verified email address
   (crates.io refuses to publish without one).
2. Create an API token at <https://crates.io/settings/tokens/new>: scope
   `publish-new` and `publish-update`, crates `rune-grammar` and
   `code-runes`, short expiry.
3. On an up-to-date checkout of the release commit, run the gate above,
   then log in and publish in order:

   ```sh
   cargo login                       # paste the token at the prompt
   cargo publish -p rune-grammar --locked
   cargo publish -p code-runes --locked
   cargo logout
   ```

   (`cargo publish --workspace --locked` does both in order with cargo 1.90
   or newer.)
4. Revoke the token at <https://crates.io/settings/tokens>.
5. For each crate, open its settings on crates.io
   (`https://crates.io/crates/<name>/settings`), Trusted Publishing, Add,
   GitHub, and enter: owner `nixpt`, repository `code-runes`, workflow
   `publish.yml`, environment empty.
6. Check it: `gh workflow run publish.yml -f verify_auth=true`.
7. Optional: tag the release commit `v0.1.0` and push the tag. The publish
   workflow then finds both versions on crates.io and skips them, which
   also proves the workflow path.

From then on, releases go through the workflow only.

## The demo page: GitHub Pages

`.github/workflows/pages.yml` builds `site/` and deploys it to GitHub
Pages on every push to `main`, and by hand (`gh workflow run pages.yml`).
It needs no secret: the deploy job authenticates with the workflow's own
OIDC token (`pages: write`, `id-token: write`).

The build job does what `site/build.sh` does, with a pinned Rust
toolchain (`RUST_TOOLCHAIN` in the workflow) and the
`wasm32-unknown-unknown` target: `npm ci` in `site/` (versions pinned by
`site/package-lock.json`), then `sh site/build.sh`, which builds the
rune-grammar wasm module with the `wasm` profile and copies the
transformers.js and ONNX Runtime Web files into `site/vendor/`. Only the
served files go into the Pages artifact (no `node_modules`, tests or
results). The model weights are never part of it; browsers fetch them
from Hugging Face.

Pages must be switched on once, by the owner, after the repository is
public (Pages on a private repository needs a paid plan): repository
Settings, Pages, Build and deployment, **Source: GitHub Actions**. Until
then the deploy job fails with a "Pages not enabled" error while the
build job still passes. After switching it on, run the workflow by hand
once; the page appears at the `homepage` URL in the root `Cargo.toml`
(`https://nixpt.github.io/code-runes/`).

To check the build locally the way the workflow runs it:

```sh
cd site && npm ci && cd ..
CARGO_TARGET_DIR=target CARGO_BUILD_JOBS=2 sh site/build.sh
```
