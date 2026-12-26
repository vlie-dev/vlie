## Exit codes

| Code | Meaning                                                                                                                                   | What to do next                                                                                            |
| :--- | :---------------------------------------------------------------------------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------- |
| `0`  | The command succeeded; `check` found nothing at or above `--fail-on` (default `error`).                                                   | Continue.                                                                                                  |
| `1`  | `check` found a diagnostic at or above `--fail-on`, `check --fix --dry-run` would edit a file, or `fmt --check` found a file to reformat. | Fix the source, or run `fmt` on the file, then run the command again.                                      |
| `2`  | The run failed: usage, configuration, untrusted workspace or internal error. It says nothing about the code.                              | Read standard error. Fix the command or the setup; for trust, ask the user. Don't edit source to clear it. |
| `3`  | A target matched no declaration, or several.                                                                                              | If nothing matched, revise the target. If several matched, pick one of the listed candidates.              |

An ambiguous direct navigation target exits `2` and lists the
candidates. Rename and range refactoring report missing or ambiguous
targets or actions with `3`.

`sync` can exit `0` and still report failed builds or unresolved
dependencies. Then the model is incomplete: fix the failures and run the
sync again with `--resync`.
