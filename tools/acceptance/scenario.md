# Release acceptance scenario

The Linux `acceptance` job of `.github/workflows/release-prepare.yml`
runs `cargo xtask release-acceptance` (using the debug `xtask` binary
built in the `build` job) against the assembled debug bundle. Each step
must pass before the release tag is created.

1. Install the candidate archive with the bundled `install.sh --assets`
   into an empty home. Verify the archive checksum and the installed
   version.
2. Prepare the Maven model dependencies with the shared mirror fallback.
   Resolve Gradle dependencies online. For each fixture, grant trust,
   sync without captured build diagnostics, and check the synced model.
   Require exactly one error, `J08001`, in `App.java`.
3. Install the candidate Linux x64 VSIX and use the shared editor
   scenario on fresh copies of both projects. Run the Neovim scenario on
   the installed executable pair. Both clients must sync successfully
   and report the deliberate diagnostic, dependency hover, and
   dependency definition.
4. Open MCP over stdio in each synced project, discover the server, list
   `vlie_eval`, and query callers of `example.answer`. Require exactly
   the Java method `example.App#caller`.

The closed `v<version>` milestone check runs earlier in the `meta` job
of `release-prepare.yml`
(`cargo xtask release-version <version> check-milestone`). The
`first-use` timing benchmark
(`cargo xtask release-first-use dist VERSION report.json`) runs
separately in the `first-use` job of
`.github/workflows/release-verify.yml` against the final optimized
release bundle. It measures installation, trust, sync, first syntax
diagnostics and first correct semantic diagnostics for Maven, Gradle and
Android, each with cold and cached build-tool dependencies. The cached
runs have a 60-second budget, and syntax must arrive before sync ends in
all runs. The JSON report is uploaded even on failure.
