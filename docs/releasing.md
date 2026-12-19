# Contributor and release runbook

## Status

This is a local publication candidate, not a published repository or GitHub-CI result.
MIT is the proposed project license (matching the existing Cargo metadata); the owner must confirm rights and the copyright notice before publication. Dependency licenses remain in THIRD_PARTY_NOTICES.md.

## Layout and local validation

The repository root is the distribution entry point: README.md and SKILL.md.
`native/` holds the Rust crate, `src/engine.js` the unchanged JavaScript reference.
The tiny root package.json makes Node treat that reference as ESM; npm install is unnecessary.
`fixtures/smoke.json` is a synthetic seed/config, not a saved or personal world.

Prerequisites for contributors only: Linux x86_64, Rust/rustup, Node 24+, Python 3.12+, and binutils/readelf. Cargo runs **inside native/** to find the musl rust-lld config. The root rust-toolchain.toml pins Rust 1.100.1 plus fmt/clippy/musl. GitHub-hosted Ubuntu 24.04 supplies rustup and Python; setup-node supplies Node. No Docker, sudo, musl-gcc or runtime on the recipient is required.

From the repository root:

```sh
rustup show active-toolchain
python3 tools/ci.py
# Equivalent tag qualification, without creating a tag or contacting GitHub:
RELEASE_TAG=v0.1.0 python3 tools/ci.py
```

This runs fmt, all-target clippy with warnings denied, locked Rust tests (including JS differential and actual SIGKILL storage tests), locked static release build, release-tool unit tests, exact source allowlist/privacy audit, ELF64 x86_64/no PT_INTERP/no DT_NEEDED checks, deterministic versioned archive construction and member/checksum inspection, then extraction and init/run/status/diff/inspect/watch/events/fork/export/import/recovery with an empty-runtime child PATH. It tests finite evolution, exact biological continuation across batch/observation boundaries, read-only checkpoint preservation, periodic checkpoint before actual SIGKILL and explicit recovery. Temporary synthetic worlds are deleted; no production path is consulted.

`dist/` contains only a versioned binary archive and its outer SHA256SUMS. The archive contains terrarium, README.md, SKILL.md, LICENSE, THIRD_PARTY_NOTICES.md, schemas/response.schema.json and inner SHA256SUMS. Sources are provided by the repository; GitHub may additionally create its standard source-code archives. The notice inventory covers Linux-target Cargo dependencies including build/dev components, Rust standard library notices and musl; notice inclusion is not a linked-component claim. Regenerate/review notices when lockfile/toolchain changes.

## Workflow security and owner gate

CI uses pull_request (not pull_request_target), push and manual events; contents:read, no repository secrets, checkout persist-credentials:false, SHA-pinned official actions, bounded timeout, GitHub-hosted disposable runners, and no shared build caches. Fork PRs receive no write token. CI artifacts (7-day retention) and logs go to GitHub only **after** an authorized push; there have been no remote operations in local preparation.

`release.yml` handles tag pushes and manual runs **on a tag**. It does nothing unless the repository variable RELEASES_ENABLED equals the string `true`. It validates Cargo/lock/SKILL/package/tag and binary version, executes the full CI path in a read-only job and transfers exactly the two release assets to the write job. The write-token job does not checkout code or run repository scripts. It creates a **draft only**, never publishes or overwrites an existing release.

Before setting RELEASES_ENABLED, the owner must explicitly authorize repository creation/push, Actions execution and artifact uploads, and release creation. Configure tag rulesets to prohibit updates/deletion of release tags and restrict creation to authorized maintainers; read those rules back too. The draft job resolves the tag through the commit API and compares it to the actual tested checkout commit before and after draft creation. If the second comparison fails, the job fails but a draft may already exist: preserve and review that draft and its tested commit/assets; do not publish it or automatically retry/overwrite it. Restore the owner-approved immutable tag association or explicitly delete the incorrect draft only with approval. These checks detect movement but are not an atomic GitHub transaction. Configure the `release` environment **first**, with a required reviewer and selected tag rule `v*`, and disable administrator bypass if appropriate. Read the settings back. Merely naming an environment does NOT create an approval rule: GitHub auto-creates missing environments unprotected. A private plan may not support required reviewers; do not pretend otherwise. Leave RELEASES_ENABLED absent/false and use separately approved manual release handling if protection is unavailable. Workflow-editing administrators are trusted; this is not a boundary against a malicious owner.

Approval sequence:

1. Confirm actual owner/name, visibility, project license/copyright and exact PUBLIC_FILES.json/manifest.
2. Re-audit candidate bytes and newly created history; initialize fresh history only in this clean tree, with a real approved Git identity. Never import the original .git or run `git add .` in the production checkout. The prepared tree has no commits, remote, tag or inherited objects.
3. After explicit remote-operation approval, create the requested repository and push the reviewed initial commit normally. Check exact remote commit/files. Observe actual Actions logs and exact-head CI status; local success is not GitHub CI success.
4. Configure and verify Actions permissions/environment protection before enabling RELEASES_ENABLED. A main push can run CI but cannot create a draft release. Review the full manifest, two assets, notices and actual CI results before approving tag `v0.1.0` or manual release workflow.
5. Push the approved tag or dispatch on that existing tag. Approve the protected-environment job only for the reviewed commit and assets. Check the resulting draft tag/commit/assets and download hashes. Publish the draft only after the owner's explicit final authorization.
6. Read back the public release and asset bytes after publication. Only then give its real URL to another AI. Do not claim these remote stages have already run.

For a new version update native/Cargo.toml, Cargo.lock, SKILL version, package.json, workflow asset names/release guard, version-specific tests and documentation together. Never silently replace v0.1.0 assets with different bytes.

## Public boundary

PUBLIC_FILES.json is the exact source-file allowlist, not a recursive-copy suggestion. `python3 tools/audit.py` emits every approved path/byte count/SHA-256 and rejects unknown files and symlinks. Only known build-output directories are excluded from that scan; those outputs are never part of the source export. .gitignore is defense-in-depth, not proof of a clean export.

Do not publish worlds, personal observations, run receipts, checkpoint generations, daily adapters, systemd/cron configuration, backups, logs, old private docs, environment files, credentials, hidden agent output or original Git history. Pattern-based secret checks plus manual boundary review reduce risk; no scanner proves universal secret absence. Inspect all future Git blobs/commit metadata before first push. The binary distribution is unsigned and experimental; checksums are integrity, not signed provenance.

## Official references checked for this design

- [Actions secure use](https://docs.github.com/en/actions/security-for-github-actions/security-guides/security-hardening-for-github-actions): least privilege, SHA pinning, untrusted input via environment, avoid privileged PR triggers.
- [Workflow syntax](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax): events, permissions, expressions, concurrency and environments.
- [Managing environments](https://docs.github.com/en/actions/managing-workflow-runs-and-deployments/managing-deployments/managing-environments-for-deployment): reviewer rules, plan limitations and unprotected implicit environment creation.

Runner images, Node/rustup distribution and GitHub policies can change; validate actual hosted logs before release. Local tests do not establish hosted network/bootstrap availability.
