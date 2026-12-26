# Daemon and sibling worktrees

Vlie normally starts `vlied` on demand and forwards commands to it.
Clients of the same build and effective daemon address share the
process. To reuse warm analysis across sibling Git worktrees, start from
one shell directory and keep its environment and umask unchanged. Use an
explicit project path for each checkout, preferably absolute.

## Check the daemon and attach

```sh
vlie daemon status
vlie check --project "<first worktree>"
vlie check --project "<sibling worktree>"
vlie daemon list --format json
```

Status reports process health, memory, clients and the log path.
Inspection never starts a daemon. If none is running, a normal check
starts one. A local call with a different environment, engine or umask
runs in a worker without attaching to the retained workspace. Changing
directory with `cd` can change exported `PWD` and `OLDPWD` and cause a
launch mismatch. Relative paths in environment search-path variables
also require a worker. Keep the same installation, shell environment,
and directory as the running daemon for these checks.

When a compatible check loads a root with a warm sibling, the daemon
reuses unchanged source artifacts and reads and parses the changed
files. Each checkout has its own analysis database, watcher, unsaved
buffers and generated sources. Confirm both roots appear in
`vlie daemon list` with the same repository group. The JSON fields
`shared_entries` and `delta_files` report shared interned artifacts and
per-worktree attach delta size; the latter is present on a warm sibling
attach. If a root is absent, check for launch differences before
assuming it attached.

## Reuse the build model

Trust is per canonical workspace root. A sibling of a trusted checkout
needs its own grant. An untrusted sibling cannot automatically sync or
reuse the model and may report an incomplete classpath. Ask the user
before granting trust. After consent, grant trust to each worktree that
needs it and check from the same directory:

```sh
vlie trust --grant "<first worktree>"
vlie check --project "<first worktree>"
vlie trust --grant "<sibling worktree>"
vlie check --project "<sibling worktree>"
```

On a trusted checkout, `check` refreshes a missing or stale model before
analysis. When the sibling's build fingerprint matches a cached
complete, reusable model, Vlie materializes `.vlie/project.json` for
that root without invoking Gradle or Maven. If the fingerprint differs
or the model depends on the original checkout, Vlie syncs that checkout
with its own build tool.

Use explicit sync when you need to run the build tool. Both `vlie sync`
and `vlie sync --trust` run a build, so for a sibling with matching
build files use the trust grant and automatic check above, even if the
check suggests syncing with trust. Keep each root's model and generated
files local to that checkout.

```sh
vlie sync --project-dir "<worktree>"
```

After repairing the cause of an incomplete model, sync from scratch:

```sh
vlie sync --project-dir "<worktree>" --resync
```

## Recover from daemon problems

If a command reports that the daemon is unavailable, inspect status and
its log. A local command can fall back to a one-shot engine when the
daemon cannot start or accept the call. A one-shot check cannot attach
to the warm sibling's retained analysis. Use that mode deliberately for
isolated jobs, such as CI, or to diagnose a daemon problem.

```sh
vlie daemon status --format json
vlie daemon logs
vlie --no-daemon check --project "<worktree>"
```

A command session hibernates ten minutes after its last call, or sooner
under the daemon's memory budget. Its next call loads cold, and a
hibernated session is no longer a warm sibling. By default the daemon
exits after 600 seconds without a client. On Linux and macOS an
operating system memory-pressure warning also causes it to exit when no
client is connected. Removed roots are reclaimed. Check status and list
before assuming any previous checkout is still warm.
