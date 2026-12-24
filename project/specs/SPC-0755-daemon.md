---
id: SPC-0755
artifact: spec
status: live
revised: 2026-12-23
states: [REQ-0768, REQ-0769, REQ-0770, REQ-0771]
---

# Vlie daemon

## Status

| Field         | Value                           |
| ------------- | ------------------------------- |
| State         | Local IPC transport implemented |
| Owning crates | `vlie-ipc`                      |

## Local transport

A local address identifies one user and build. The caller supplies the
build ID as 1–48 lowercase ASCII letters, digits, hyphens, or
underscores. The workspace path plays no part in endpoint selection.
Lowercase IDs keep endpoint names distinct on case-insensitive systems.

- On Linux and macOS, the socket is
  `$XDG_RUNTIME_DIR/vlie/vlied-<build_id>.sock`. The fallback is
  `$TMPDIR/vlie-<uid>/vlied-<build_id>.sock`, using `/tmp` when needed.
  The crate resolves absolute base directories and skips missing or
  overlong candidates. The socket path must fit the platform's address
  field with room for its terminating NUL. The socket directory must be
  owned by the effective user with mode `0700` and cannot be a symbolic
  link. Its ancestors must be owned by root or the effective user. An
  ancestor writable by group or others must have the sticky bit set.
- On Windows, the address is `\\.\pipe\vlied-<sid>-<build_id>`. The
  protected discretionary access control list grants access only to the
  user's SID. The first instance claims the pipe name exclusively. The
  pipe accepts local connections only.
- Each side verifies the peer before exchanging frames. Unix uses kernel
  peer credentials to compare UIDs. Windows queries the peer process ID
  from the pipe and compares the SID in its process token. A credential
  failure closes the connection without a protocol reply.

An endpoint probe opens the transport without sending an application
frame. A missing endpoint is absent. A reachable endpoint is live. A
full Unix listen queue or a busy Windows pipe also counts as live. The
client retries a busy endpoint within its connection and handshake
deadline. An owned Unix socket that refuses connections is stale. Other
errors, including an unexpected endpoint file or permission failure,
surface to the caller. Binding leaves existing endpoints in place. The
caller owns cleanup under its startup lock.

## Local wire protocol

Each frame is a four-byte unsigned big-endian payload length followed by
one postcard value. Payloads are limited to 8 MiB. The decoder rejects
trailing payload bytes.

The first client frame is `Hello { build_id, ipc_protocol_version }`.
The current protocol version is 1. The server returns `Accept` for a
matching build ID and protocol version, or `Refuse(Build)` or
`Refuse(Protocol)` and closes. The transport compares the build ID and
protocol version during the handshake. The caller owns launch-option
compatibility. The client has five seconds to connect and finish the
handshake, and the server gives each accepted connection five seconds to
finish its handshake. The listener returns a peer-verified connection
before the handshake so the caller can process concurrent clients. It
reports credential rejection separately from listener failure.
Application messages are available once the handshake succeeds.

Requests carry a caller-assigned `u64` ID, a method name, and
method-specific bytes. Responses, cancellation, and progress correlate
with that ID. A request can carry raw stdin, stdout, or stderr chunks. A
stream-end message closes that stream for the request independently of
the connection. Send and receive halves can be driven concurrently.
