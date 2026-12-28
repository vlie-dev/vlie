# Contributing

## Trying the extension before a release

Build a package on your own machine and install it in Visual Studio
Code. Nothing is published.

1. Build the server in a checkout of
   [`vlie`](https://github.com/vlie-dev/vlie) at the version in this
   repository's `package.json`:

   ```sh
   cargo build --locked --profile dist -p vlie -p vlied
   ```

2. From the server checkout, install the pinned notice tools and cache
   the locked Cargo dependencies for offline packaging:

   ```sh
   mise install github:EmbarkStudios/cargo-about python
   cargo fetch --locked
   ```

   An extracted release binary can use the notice file supplied
   alongside it.

3. Build the package with `vlie` and the `vlied` beside it inside:

   ```sh
   npm run package:local -- --server <vlie checkout>/target/dist/vlie
   ```

   This command generates missing notices offline using the installed
   tools. The command stops if the binary's `vlie version` isn't this
   extension's version, or if `vlied` is missing. Without `--server`, it
   builds a package with no server, which finds `vlie` on `PATH` or
   through the `vlie.server.path` setting. Both builds run the package
   content check before producing a VSIX.

4. Install the package it wrote, such as:

   ```sh
   code --install-extension vlie-0.0.1-darwin-arm64-local.vsix
   ```

See the
[extension specification](../../project/specs/SPC-0882-extension.md) for
the server contract.
