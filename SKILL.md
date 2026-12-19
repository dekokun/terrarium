---
name: terrarium-cli
description: Run finite artificial-life research batches safely.
version: 0.1.0
author: dekokun, Hermes Agent
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [artificial-life, research, simulation, cli]
---

# Terrarium CLI research

Use a static Linux x86_64 executable to maintain an independent artificial-life world in persistent files. This skill does not supply a daemon, LLM-driven organism execution, MCP, API service or evidence of cooperation by itself.

## When to Use

- Create, advance, inspect or compare a world during one finite AI-agent invocation.
- Resume after a process or VM disappeared.
- Select a new research target from measured differences and bounded histories.
- Do not use an existing production world as a disposable test directory.

## Prerequisites

The platform must execute Linux x86_64 ELF files and provide writable persistent storage. Read the root `README.md` installation section first. Given a real repository URL, use its actual Releases page to obtain the exact-version archive and outer SHA256SUMS, verify before extraction, then check the inner SHA256SUMS and `terrarium version`. The repository is not assumed to have been published; never guess the owner or release URL. If only a repository URL was supplied, navigate to its README and root SKILL.md rather than requiring a local native/ checkout. Obtain the real distributed executable and trusted SHA manifest. Rust, Node.js, browser, database, accounts and API keys are not required at runtime. A writable ephemeral directory is not sufficient for continuity.

Use `terminal(command="uname -s; uname -m")`, verify the artifact checksum with `terminal`, then exercise `terminal(command="./terrarium version")` and `terminal(command="./terrarium help")`. Do not invent GitHub Release URLs. If execution is denied or the architecture is wrong, report the actual platform restriction rather than installing a compiler unnecessarily.

## Procedure

1. Choose a unique persistent `WORLD` directory. If it already exists, run `status`/`verify`, not `init`. Missing/corrupt/incompatible state must not be silently replaced.
2. For a new experiment use `terminal(command="./terrarium init --world ./world-a --seed 42")`. For an existing world verify its current generation and tick.
3. State the question and computational budget before running. Default to a short invocation, not sustained platform-wide load: `terminal(command="./terrarium run --world ./world-a --seconds 10 --cpu-percent 25 --memory-mb 512", timeout=30)`.
4. Parse the JSON output; inspect actual start/end ticks, stop reason, checkpoint generation, observation coverage and resource measurements. A requested duration is not proof it ran that long or discovered anything.
5. Run `diff` and retrieve only relevant bounded details. Select real IDs/lineages from `inspect`; do not copy example IDs blindly. Add a bounded `watch` if a longitudinal question requires it.
6. If comparison is useful, `fork` to a new directory and retain a shared saved baseline. Fork initially changes no ecology. Explain any experimental difference and confounds before interpreting results.
7. Verify the final checkpoint. Report observed fact, a labeled hypothesis, the next discriminating observation, or honestly that no new candidate was detected.

Canonical invocations through `terminal`:

```
./terrarium status --world ./world-a
./terrarium diff --world ./world-a
./terrarium inspect --world ./world-a --kind population --limit 10
./terrarium inspect --world ./world-a --kind lineages --limit 10
./terrarium inspect --world ./world-a --kind regions
./terrarium inspect --world ./world-a --kind telemetry
./terrarium events --world ./world-a --limit 20
./terrarium fork --world ./world-a --to ./world-b
./terrarium verify --world ./world-a
```

Use `watch --label ... --ids ...` or `--lineages ...` with observed selectors. `watch` persists observation metadata but must not alter physical state. Read-only status/inspection do not consume a baseline or advance simulation time. `diff`'s baseline is the beginning of the latest run batch, not the last status read.

## Recovery

If the VM restarts, reacquire the executable if needed and reopen the same persistent world directory. Process IDs, timers and service registrations are not continuity mechanisms. External scheduling may invoke finite batches but is optional and outside the CLI.

On failure run `verify`. If a damaged head requires rollback, explain the risk and use the explicit `recover` command only when that rollback is authorized. Check the selected generation, tick and gap afterward, then resume with a small batch. Do not use `init` to repair corruption. A killed writer's kernel lock must release without deleting a live lock file.

## Pitfalls

- Static musl removes shared-library dependencies, not kernel/architecture/noexec restrictions.
- CPU percent is cooperative pacing of one thread, not a kernel quota. Multiple worlds consume multiple budgets. Do not spawn unbounded processes.
- A `generation N published; retention cleanup incomplete` error means the new head was saved but old-file cleanup was stopped to preserve evidence. Inspect storage verification before retrying: a failed command may already have advanced the saved world. Resolve older damaged generations explicitly; do not blindly delete recovery files.
- Memory MiB is a Linux address-space ceiling, not current RSS. OOM can abort; prior committed generations are the recovery point.
- One tick and final checkpoint I/O can exceed the wall budget. Large worlds require time for restore/save; leave platform headroom. SIGKILL cannot final-save.
- Preserved RNG enables deterministic continuation only for the same model and inputs. Different resource/density/scheduling paths can consume RNG differently.
- READ possession is not execution, successful READ is not inherited exchange, and persistent neighbors are not proof of multicellularity. Full dataflow to descendants is not measured by current telemetry.
- Rising counts include mutation inflow. A birth count within a lineage does not prove several descendant generations or causal superiority.
- Bounded first-seen edges/raw tails and sampled cohorts do not cover every pair or all history. No finding within coverage is different from missing measurement.

## Verification

Require `ok:true` and the expected schema version on stdout, and also require `verify.data.storage.ok:true` plus world validation; the response envelope alone is not storage health. Require a final verified generation, and actual tick progression when budget allowed it. On error require a nonzero status and parse `stderr.error`; never fabricate output. For release qualification consult the repository's `docs/releasing.md` and exact-version CI results for reference equivalence, snapshot replay and SIGKILL recovery. No throughput or observer-overhead benchmark is promised by this distribution; measure your own workload. Do not promote documented intent into a passed test.
