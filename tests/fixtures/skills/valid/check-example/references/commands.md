# Command reference

> ```console
> $ vlie check --format json
> []
> ```

```starlark
method = workspace.find("p.Shape#area").items[0]
file = workspace.file("src/q/Use.kt")
[method.callers().items[0].declaration.target, file.diagnostics()[0].severity]
```

```text
vlie check --not-a-real-flag
```
