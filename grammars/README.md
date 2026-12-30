# Grammars

The editor assets every Vlie plugin shares: the Java and Kotlin TextMate
grammars, the pinned Java and Kotlin Tree-sitter grammars and one
editor-neutral file of editing rules. Each plugin under `../editors/`
reads them at its own commit. `SPC-0880` is the contract a plugin relies
on for what this directory holds.

| Path                               | What it holds                                                                                          |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `textmate/java.tmLanguage.json`    | The Java grammar, scope `source.java.vlie`. Generated; don't edit it by hand.                          |
| `textmate/kotlin.tmLanguage.json`  | The Kotlin grammar, scope `source.kotlin.vlie`. Generated; don't edit it by hand.                      |
| `textmate/sources.toml`            | Each TextMate grammar's upstream repository, commit, licence and Vlie's changes to it.                 |
| `textmate/tests/`                  | Scope assertions for the syntax Vlie's changes add.                                                    |
| `tree-sitter/pins.toml`            | The pinned Tree-sitter grammars, each a repository and a full commit SHA, with the reason for the pin. |
| `editing-rules.json`               | Comment tokens, brackets, auto-closing and surrounding pairs, and indent triggers, per language.       |
| `schema/editing-rules.schema.json` | The JSON Schema `editing-rules.json` must validate against.                                            |
| `corpus/`                          | Java 25 and Kotlin files that every grammar must read without an error.                                |
| `third-party/`                     | The licence of each upstream grammar.                                                                  |

The repository holds no Tree-sitter query. Each plugin keeps its own
highlight and indent queries, because Zed and Neovim name their captures
differently.

## Using it from a plugin

A plugin reads only the paths above, at its own commit. A plugin that
copies a TextMate grammar ships the licence the grammar's
`information_for_contributors` names, from `third-party/`. A plugin that
builds a Tree-sitter grammar fetches the pinned commit from the pinned
repository itself.

The editing rules carry no regular expression and no indentation rule,
because the server indents through `textDocument/onTypeFormatting`.
`indentTriggers` lists the characters the server re-indents after, for
an editor that decides itself when to ask.

## Working on it

You need [mise](https://mise.jdx.dev). It installs Node.js, a JDK 25 and
the reference kotlinc, and runs every check CI runs:

```sh
mise install
mise run install
mise run check
```

Change a TextMate grammar by editing `scripts/derive-textmate.mjs` and
`textmate/sources.toml`, then run `mise run derive`, because CI fails
when a committed grammar differs from what the script derives. Add a
scope assertion under `textmate/tests/` for each change, and print a
file's scopes with `mise run scopes -- <file> [first-line] [last-line]`.

Move a Tree-sitter pin by changing its `commit` and `reason` in
`tree-sitter/pins.toml`, and check every plugin's queries against the
new grammar in the same pull request. `known_failures` lists the corpus
files a pinned commit can't parse; the check fails once one parses, so
the entry is removed with the pin move that fixes it.

## Licence

Apache License 2.0, as `vlie` itself, except the derived grammars, which
keep their upstream licences. `NOTICE` lists each one.
