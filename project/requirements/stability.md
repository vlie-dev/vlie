---
artifact: requirements
topic: stability
revised: 2026-12-25
---

# Public surface stability requirements

## REQ-0800

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: judgement
- verifier: person

Released diagnostic codes MUST keep their meaning: a code that has
shipped in a release is never reassigned, a retired code is never reused
for another condition, and a renamed code keeps the old code as an alias
for at least one minor release.

REQ-0800 tightens `REQ-3400`: the keep-the-meaning rule holds across
major versions too. A user pins a code in a suppression, a baseline, or
a severity override. A changed meaning silently suppresses or reports
the wrong condition.

## REQ-0801

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: judgement
- verifier: person

A `.vlie.toml` key MUST NOT be removed or given a different meaning in a
minor release, and a deprecated key MUST produce a warning for at least
one minor release before it is removed.

A configuration file lives in the user's repository and outlasts the
Vlie version that wrote it.

## REQ-0802

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: judgement
- verifier: person

The `vlie` subcommands, flags, and exit codes MUST follow the same
stability rules as `.vlie.toml` keys: no removal or change of meaning in
a minor release, and a deprecation period of at least one minor release.

Scripts and CI jobs call `vlie` and branch on its exit status.

## REQ-0803

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: judgement
- verifier: person

The JSON, SARIF, and agent output schemas MUST follow the same stability
rules as the command surface: a field is neither removed nor given a
different meaning in a minor release, and a deprecated field stays for
at least one minor release.

Downstream consumers parse these outputs. This extends the schema
stability of `REQ-8860` with a removal rule.

## REQ-0804

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: judgement
- verifier: person

The Starlark extension API and any WASI extension interface MUST be
SemVer-versioned, an extension MUST name the API version it needs, and
Vlie MUST support the current and the previous major version of each.

Extension authors need a stated window in which their extension keeps
loading.

## REQ-0805

- class: non-functional
- status: approved
- revised: 2026-12-25
- verification: judgement
- verifier: person

The Vlie client protocol version MUST increase on every observable
change to custom requests, notifications, commands and arguments,
settings, initialization options, URI schemes or their payload shapes.
Standard LSP capabilities use LSP negotiation. A removed or changed
custom surface MUST coexist with its replacement for one protocol
version. CI MUST reject custom surface changes without a protocol bump.

Plugins negotiate the client protocol as specified by REQ-9968.

## REQ-0806

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: judgement
- verifier: person

Before version 1.0, a release (a `0.0.N-pre-alpha` pre-alpha release or
a minor release) MAY break a public surface only with an entry under a
`Breaking` heading in `CHANGELOG.md`; from version 1.0, a breaking
change MUST ship in a major release. This is the only exception to
`REQ-0801` through `REQ-0804`, and it never permits reusing a retired
diagnostic code (`REQ-0800`).

A reader of the changelog finds every incompatible change in one place.
