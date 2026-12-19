# Terrarium CLI — researcher-oriented artificial life

A finite-batch artificial-life laboratory for AI agents. The Linux x86_64 release is a **fully static musl executable**: running it needs no Rust, Node.js, browser, account, API key, database or service manager. The LLM chooses questions and interprets evidence; it does not execute organisms or mutations.

This is an experimental Rust implementation. New worlds are the default. Compatibility, throughput, RSS and observer costs must be measured for the recipient's workload, not inferred from the implementation language. The synthetic release checks are described in `docs/releasing.md` in the source repository; private habitat benchmarks are not distributed. Do not replace an existing browser habitat with this CLI without making that decision separately.

## Distribution status and installation

The source repository is [dekokun/terrarium](https://github.com/dekokun/terrarium), initially private for CI validation. No Release has been published yet. CI artifacts are validation builds, not published Releases. Public visibility and Release publication require separate owner approval. After **v0.1.0** is published, open the repository's **Releases** page, select **v0.1.0**, and download exactly:

- `terrarium-v0.1.0-x86_64-unknown-linux-musl.tar.gz`
- `SHA256SUMS` (the archive checksum)

A browser download is sufficient. Alternatively, **only if using GitHub CLI**, run this optional download step in a new empty directory first:

```bash
(
set -eu
# Set REPO to the verified owner/name from the real URL supplied by the owner.
: "${REPO:?Set REPO to a verified owner/name first}"
gh release download v0.1.0 --repo "$REPO" \
  --pattern terrarium-v0.1.0-x86_64-unknown-linux-musl.tar.gz --pattern SHA256SUMS
)
```

**Both download routes:** from the directory containing the two downloaded files,
run the mandatory verification/extraction block below. It does not use GitHub CLI.
The subshell stops on failure before extraction or execution:

```sh
(
set -eu
archive=terrarium-v0.1.0-x86_64-unknown-linux-musl.tar.gz
# A valid checksum of some OTHER file is not verification of this archive.
test "$(wc -l < SHA256SUMS)" -eq 1
test "$(cut -c 67- SHA256SUMS)" = "$archive"
sha256sum --strict -c SHA256SUMS || exit 1
expected_files=$(printf '%s\n' LICENSE README.md SKILL.md THIRD_PARTY_NOTICES.md schemas/response.schema.json terrarium)
expected_members=$(printf '%s\n' "$expected_files" SHA256SUMS | LC_ALL=C sort)
members=$(tar -tzf "$archive")
test "$(printf '%s\n' "$members" | LC_ALL=C sort)" = "$expected_members"
# Exact names alone do not exclude symlinks/hardlinks/devices.
details=$(tar -tvzf "$archive")
if printf '%s\n' "$details" | grep -q '^[^-]'; then
  printf '%s\n' 'Refusing non-regular archive member' >&2
  exit 1
fi
mkdir terrarium-v0.1.0
tar -xzf "$archive" --no-same-owner --no-same-permissions -C terrarium-v0.1.0
cd terrarium-v0.1.0
test "$(cut -c 67- SHA256SUMS)" = "$expected_files"
sha256sum --strict -c SHA256SUMS || exit 1
./terrarium version
)
```

Use a new empty download directory. Installation uses standard Linux tools (`gh` for this optional download route, `tar`/`gzip`, `sha256sum`, `cut`, `wc`, `sort`, `grep` and a POSIX shell). The block enforces the exact archive/member/checksum filename lists and regular-file types before extraction/execution. Stop on a failed check; do not extract or execute a mismatched file. The **outer** checksum verifies the archive, the **inner** checksum verifies the binary and bundled docs/notices/schema. SHA-256 detects corruption, not authenticity if both payload and manifest were replaced: obtain the repository URL and expected digest through a trusted channel. There is no `curl | sh` installer, root install, or background process. See [release and contributor checks](docs/releasing.md) in the source repository (not included in the binary archive).

## Check the verified executable

First complete the exact archive/member/inner-manifest checks above. A standalone
`sha256sum -c` on an arbitrary manifest is not an alternative installation procedure.
In your current shell, enter the newly verified extraction directory before using
these non-mutating startup checks:

```sh
cd terrarium-v0.1.0
uname -s
uname -m
./terrarium version
./terrarium help
```

Supported execution target: Linux x86_64. Static linking removes glibc/shared-library installation requirements, not the need for a compatible Linux kernel or permission to execute files. A `noexec` filesystem or restricted platform can still prevent startup. If `file`/`readelf` are installed, ELF inspection can additionally confirm no interpreter/shared dependencies. Do not install Rust just to run the release.

## First research cycle

For commands below, work in the directory containing the extracted `terrarium` executable (after the subshell above succeeds, `cd terrarium-v0.1.0` in your current shell). Choose an explicit writable, persistent directory. Nothing runs after the batch process exits.

```sh
./terrarium init --world ./world-a --seed 42
./terrarium run --world ./world-a --seconds 10 --cpu-percent 25 --memory-mb 512
./terrarium status --world ./world-a
./terrarium diff --world ./world-a
./terrarium inspect --world ./world-a --kind population --limit 10
./terrarium events --world ./world-a --limit 20
./terrarium verify --world ./world-a
```

`run` restores → evolves → checkpoints → saves → returns start/end differences and bounded observations. Its time budget includes preparation but final checkpoint I/O can extend total duration. A tick is indivisible: one large tick can exceed a requested short deadline. A requested budget does not guarantee a discovery or even progression if restoration consumes the budget.

Default batch: 10 wall seconds, cooperative 25% of one CPU core, 512MiB virtual-address-space ceiling, checkpoint about every 2 seconds, 3 retained generations. No daemon, systemd or cron is required. These are optional external ways to invoke another finite batch. After VM replacement, run the binary against the same persistent directory; do not depend on remembered PIDs, installed timers or temporary storage.

## Ask a research question

The model begins with an ancestor that reproduces through executed allocation, individual-cell copying and division. Existing instructions include local READ, self-WRITE and register-sourced COPY_R. The presence of those capabilities is designed, not itself a discovery.

1. Inspect the actual current code, lineage and geography rather than naming a strategy from population counts.
2. Choose one distinction: READ carriers versus executed reads; an original individual surviving versus descendants replacing it; inherited code versus a temporary register value.
3. Watch explicit organisms or lineages, then run another bounded batch.
4. Fork the same saved baseline for comparisons. A fork initially changes no ecological condition. Different starting density/resources/RNG consumption are confounds, not evidence of cooperation.
5. Report a measured finding, a candidate, no candidate within coverage, or unmeasured. Do not make up an interesting result.

```sh
./terrarium inspect --world ./world-a --kind lineages --limit 10
./terrarium watch --world ./world-a --label chosen-group --ids 12,14
./terrarium run --world ./world-a --ticks 500 --cpu-percent 50
./terrarium inspect --world ./world-a --kind cohorts
./terrarium inspect --world ./world-a --kind regions
./terrarium inspect --world ./world-a --kind telemetry
./terrarium fork --world ./world-a --to ./world-b
```

Example IDs above are placeholders: select real IDs from `inspect`. Default worlds are small and finite; configure explicit capacity/space at init, not by silently altering an ongoing experiment:

```sh
./terrarium init --world ./larger-world --seed 42 --config '{"patches":128,"maxPopulation":2048,"maxMemory":131072,"archiveLimit":4096,"lineageLimit":4096}'
```

`diff` uses the latest batch's start as its baseline, not an implicit cursor consumed by every status read. Read-only commands do not advance world time, RNG or the checkpoint generation. `watch` changes only observational metadata and commits a generation; it is not a physical intervention.

## Resource budgets

- `--ticks N` is finite, `--seconds S` is finite; if both are set, the first bound reached wins. A tick-only run also has a one-day wall safety ceiling.
- `--cpu-percent 1..100` is cooperative single-core pacing, not an OS cgroup guarantee. Preparation and checkpoint I/O are outside that pacing calculation; one heavy tick is not preempted.
- `--memory-mb 32..65536` applies Linux `RLIMIT_AS`, a hard address-space limit, not a reservation or an RSS target. Allocation failure can abort the process; the previous committed checkpoint must remain intact. Large imports require a larger explicit limit. File imports have a conservative size admission check.
- `--checkpoint-seconds 0.05..3600`, `--keep 2..32` trade write cost, retained disk and maximum uncheckpointed progress. Default retention is 3 generations. Disk space and permissions are still required; failure to save is an error.
- `--observe full|none`, `--sample-every N`, `--bin-size N` control observation cost. None creates an explicit observation gap; it does not turn off the engine's existing bounded physical trace/events.
- No multi-core execution within one world is currently promised. Parallel independent worlds are separate processes and consume separate budgets; do not launch unbounded workers on a shared AI platform.

For long wall runs, supply an explicit budget approved for your platform. Finish early enough to allow final persistence. SIGTERM/SIGINT request a tick-boundary save; SIGKILL cannot run a final-save handler.

## Persistence and recovery

World directories contain a versioned head manifest and immutable checksummed generations. Commit writes and syncs the new generation before atomically updating and syncing the head. Retention cleanup follows commit. The kernel releases the writer lock on process death; a stale PID file does not prevent recovery.

```sh
./terrarium verify --world ./world-a
./terrarium recover --world ./world-a
./terrarium status --world ./world-a
./terrarium run --world ./world-a --seconds 5
```

If retention validation encounters a missing/corrupt generation or uncertain I/O, commit preserves all recovery candidates and reports `generation N published; retention cleanup incomplete` after the new head has been saved. This is an error, not a rolled-back commit; inspect `verify` and preserve the directory before resolving the older files. Do not blindly repeat failed batches: the saved head may already have advanced. The requested generation count can temporarily be exceeded while cleanup is blocked.

Normal load does **not** silently choose an older generation. On corruption/version mismatch it reports an error and does not create ancestors. `recover` is an explicit rollback decision; inspect its selected generation and lost-progress/gap implications. Do not run `init` as a recovery command. Avoid simultaneous writers; busy locks fail clearly. Preserve the entire world directory when transferring between VMs. Filesystem durability still depends on the persistent volume honoring rename/fsync; this is not replication or protection against disk loss.

Optional browser-v2 import is a convenience, not a promised migration layer:

```sh
./terrarium init --world ./import-test --import ./copied-browser-snapshot.json --memory-mb 4096
./terrarium export --world ./import-test --output ./exported-snapshot.json --memory-mb 4096
```

Only use a copy. Unsupported/malformed states fail; they are never silently translated or replaced with a new world.

## Output contract and limits

Success: one JSON document on stdout with `schemaVersion`, `ok:true`, `command`, `data`. Errors: JSON on stderr with `schemaVersion`, `ok:false`, `error.code`, `error.message`, nonzero exit. Version 1 of the response envelope is documented in `schemas/response.schema.json`. Treat schema changes as version changes, not prose changes.

Counts, coverage and retention accompany observations. Full mode bounds raw READ records, first-seen edges, spatial/cohort frame history and watches. READ attempts/successes are not carrier prevalence. Cumulative regional execution exposure is not a population census. Missing history is not evidence of absence. Current limits do not establish READ→WRITE/COPY_R→descendant provenance, sexual reproduction, mutual dependence or multicellularity. Co-location, a READ edge or a rising variant count alone cannot establish those claims.

## Build for contributors

Rust toolchain is needed only on the build machine:

```sh
cd native
rustup target add x86_64-unknown-linux-musl
cargo test
cargo build --release --locked --target x86_64-unknown-linux-musl
```

For distributable artifacts run `python3 tools/ci.py` from the repository root; unlike the bare build commands above it remaps builder source paths and scans the actual ELF for private paths/secrets before packaging. For contributor commands above, first `cd native` from the repository root so `.cargo/config.toml` selects the static linker. Node.js 24+ is required by the JavaScript-reference differential tests, but not by the executable. `engine.rs` contains no OS adapters. CLI/storage/resource control are Linux adapters, kept separate for a possible future WASM host; WASM itself is not delivered in this version.
