# Daemon and sibling worktrees

Run commands from the root of the checkout you intend to analyze. Vlie
normally starts `vlied` on demand and forwards commands to it. Clients
of the same build and effective daemon address share the process. Keep
using that daemon as you move between sibling Git worktrees.

## Check the daemon and attach

```sh
vlie daemon status
vlie check
vlie daemon list
```

Status reports process health, memory, clients and the log path. Status
and list inspect an existing daemon without starting one. If none is
running, a normal `check` starts one. After checking the first worktree,
change to the sibling's root and run `vlie check` there. The daemon
attaches the new root automatically, reusing unchanged source artifacts
from the warm sibling and reading and parsing the changed files. Each
checkout has its own analysis database, watcher, unsaved buffers and
generated sources.

Use `vlie daemon list` to inspect the retained roots and repository
groups. JSON output includes shared entry counts and, for a warm sibling
attach, the delta file count.

```sh
vlie daemon list --format json
```

## Reuse the build model

On a trusted checkout, `check` refreshes a missing or stale model before
analysis. When the sibling's build fingerprint matches a cached
complete, reusable model, Vlie materializes `.vlie/project.json` for
that root without invoking Gradle or Maven. If the fingerprint differs
or the model depends on the original checkout, Vlie syncs that checkout
with its own build tool. Ask the user before granting trust to a root.

Use explicit sync when you need to run the build tool, for example to
refresh an incomplete model after repairing dependency resolution.

```sh
vlie sync
```

Avoid running explicit sync in every sibling solely to initialize its
model. Let `check` perform automatic model reuse. Keep each root's model
and generated files local to that checkout.

## Recover from daemon problems

If a command reports that the daemon is unavailable, inspect status and
its log. A local command can fall back to a one-shot engine when the
daemon cannot start or accept the call. A one-shot check cannot attach
to the warm sibling's retained analysis. Use that mode deliberately for
isolated jobs, such as CI, or to diagnose a daemon problem.

```sh
vlie daemon status --format json
vlie daemon logs
vlie --no-daemon check
```

Keep the daemon running between worktrees. It reclaims removed roots and
can hibernate idle sessions under memory pressure; the next call loads a
hibernated workspace again.
