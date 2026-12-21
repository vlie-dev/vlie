# Contributing

## Trying the extension before a release

Build a package on your own machine and install it in Visual Studio Code.
Nothing is published.

1. Build the server in a checkout of [`vlie`](https://github.com/vlie-dev/vlie)
   at the version in this repository's `package.json`:

   ```sh
   cargo build --locked --profile dist -p vlie
   ```

2. Build the package with that binary inside:

   ```sh
   npm run package:local -- --server <vlie checkout>/target/dist/vlie
   ```

   The command stops if the binary's `vlie version` isn't this extension's
   version. Without `--server`, it builds a package with no server, which
   finds `vlie` on `PATH` or through the `vlie.server.path` setting.

3. Install the package it wrote, such as:

   ```sh
   code --install-extension vlie-0.0.1-darwin-arm64-local.vsix
   ```

See the [extension specification](../../project/specs/SPC-0882-extension.md) for the server contract.
