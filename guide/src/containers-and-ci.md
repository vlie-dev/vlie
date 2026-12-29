# Containers and CI

Vlie runs cleanly in single-shot CI pipelines and across container or
devcontainer boundaries using a host or sidecar daemon.

## Running in CI

Disable the background daemon with `--no-daemon` or `VLIE_NO_DAEMON=1`
so each job runs in its own process and leaves nothing behind.

To trust a workspace without running a build (for example when using
`.vlie/extensions/` or an existing model), use `vlie trust --grant`:

```sh
export VLIE_NO_DAEMON=1
vlie trust --grant /path/to/project
vlie sync --project-dir /path/to/project
vlie check --all --no-sync --project /path/to/project --format sarif --output vlie.sarif
```

CI output formats:

- `--format sarif`: SARIF 2.1.0 (unlimited diagnostics unless `--limit`
  is set).
- `--format github`: GitHub Actions workflow annotations.
- `--format gitlab`: GitLab Code Quality JSON.
- `--format json`: line-delimited JSON for scripts and baselines.

Use `--baseline <FILE>` to fail only on newly introduced diagnostics,
and `--strict` to also fail with exit code `2` on CST or HIR structural
violations.

## Connecting from a container or devcontainer

A `vlie` client inside a container can connect to a `vlied` running on
the host or in a sidecar container.

Start the daemon with a listening address and access controls:

```sh
# On the host or sidecar:
vlie daemon start --listen tcp://0.0.0.0:7450 --token-file ~/.vlie-token \
  --allow-root /worktrees --token-root /worktrees/wt1 \
  --allow-library-root /home/build/.m2
```

Point the container client at the same address and map differing paths:

```sh
# Inside the container:
export VLIE_DAEMON_ADDRESS=tcp://host.docker.internal:7450
export VLIE_DAEMON_TOKEN="$(cat /run/secrets/vlie-token)"
export VLIE_PATH_MAP='/workspace:/worktrees/wt1;/home/container/.m2:/home/build/.m2'
cd /workspace
vlie check
```

### Addresses and precedence

Supported address schemes:

- `unix:///path/vlied.sock` (including a Unix socket bind-mounted into a
  container and used by the same user)
- `npipe://\\.\pipe\name` (Windows named pipe)
- `tcp://host:port` (requires a bearer token; unencrypted, so keep it on
  loopback or a private container network)

Set the address via `[daemon] address` in user `config.toml`,
`VLIE_DAEMON_ADDRESS` (or alias `VLIE_DAEMON_ADDR`), or `--daemon-addr`
(highest precedence). When an address is set, `vlie` never starts a
local daemon or falls back to local execution: an unreachable daemon is
an error. The client and daemon may be different Vlie builds that share
a protocol version.

The daemon still exits after its idle timeout; raise
`VLIE_DAEMON_IDLE_TIMEOUT_SECS` (or `VLIE_DAEMON_IDLE_SECS`) to keep it
running longer.

### Path mapping and confinement

When client and daemon see different filesystem paths, declare one or
more `--path-map CLIENT_ROOT:DAEMON_ROOT` options or a
semicolon-separated `VLIE_PATH_MAP`. The daemon translates CLI paths,
project model paths, MCP source paths, and LSP file URIs.

Administrators can repeat:

- `--allow-root <DIR>`: restrict workspace admission to paths under this
  daemon-side directory.
- `--token-root <DIR>`: restrict a TCP bearer token to workspaces under
  this directory.
- `--allow-library-root <DIR>`: admit mapped dependency caches outside
  the workspace.

A confined attachment reads a model prepared inside the container, runs
analysis and formatting within its workspace, and refuses build
execution, trust changes, and `fmt --changed-since`. The daemon runs
commands with its own environment and toolchains.
