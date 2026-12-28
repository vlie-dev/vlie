# Release acceptance scenario

The Linux acceptance job runs `cargo xtask release-acceptance` (using
the `xtask` binary built in the `build` job) against the assembled
release bundle. Each step must pass before publication.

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
5. For a tag, require exactly one GitHub milestone with the tag's name
   and zero open issues. Manual runs exercise the artifact scenario.
