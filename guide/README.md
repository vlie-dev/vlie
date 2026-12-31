# Writing the user guide

The pages under `src/` are built with
[mdBook](https://rust-lang.github.io/mdBook/) and published at
`https://vlie.dev`. Add each new page to `src/SUMMARY.md`.

```sh
mise install                # mdBook and lychee, among the other tools
mise run guide-links        # build into target/guide and check links
mise run guide-pages        # check the pages against their sources
mise run guide-test         # also run the verified commands
```

## Verified commands

Mark a shell block `console verified` to run it with
`mise run guide-test`. CI doesn't run it, so do this after you change a
command. It runs in a fresh copy of the Maven project and of the Gradle
project under [`projects/`](projects/), so it must hold for both. The
harness first builds each project, so a change to one must keep it
compiling.

````markdown
```console verified exit=1
$ vlie check
...
...: error[J08001]: ...
```
````

- A line that starts with `$ ` is a command; a trailing `\` continues
  it.
- The lines after a command are its output, which must match in full.
  `...` matches any text, and a line of only `...` any number of lines.
  With no lines, the output is not checked.
- Every command exits 0; `exit=N` states the status of the block's last
  command.
- `VLIE_SOURCE` names the checkout, for commands that install from it.
- `needs=PROGRAM` skips the block where `PROGRAM` is not on `PATH`. With
  `VLIE_TEST_REQUIRE` set, it fails instead.

A page's run starts with a `~/.vimrc`, and Emacs, Neovim and Helix
configuration, as a user may have. A page that overwrites one fails.

## Editor pages

Each directory under `editors/` has a page `src/editors/<name>.md`,
listed in `src/SUMMARY.md` and linked from the directory's `README.md`
as `https://vlie.dev/editors/<name>`. `guide-pages` fails without them.

`guide-pages` also compares the tables of
[`src/supported-platforms.md`](src/supported-platforms.md) with the
files their values come from, so change both together.

`cargo xtask guide-test` defines these rules, and
[SPC-0884](../project/specs/SPC-0884-packaging-and-release.md) records
them.
