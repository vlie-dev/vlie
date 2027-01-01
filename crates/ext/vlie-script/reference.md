# Vlie script API 0.1.0

This file is generated from the declarations in `crates/vlie-script`; do
not edit it. A script reads the same with `api()`.

A script is one Starlark file. It returns the value of its last
expression, or of `main(args)` when it defines `main`. The value is
written as JSON. `print` goes to the log. Nothing outside the workspace
is readable and `load` is off.

A script declares its arguments as
`ARGS = {"name": arg.string(doc = "...")}`, one statement at the top
level, and reads them as `args.name` in `main`.

A transform can define `main(ctx, args)` and return `ctx.edits`. Its
staged changes form a validated transaction on the host's snapshot.
`ctx` also names the workspace in inline text. `api("edits")` lists the
edit primitives. `api("tx")` lists the transaction staging calls. Use
`dry_run` to preview changes or `commit` to apply them in a trusted
workspace. Open files in version-capable attached editors change in
their buffers and stay unsaved; the atomic writer writes the remaining
files. `restore_incomplete` means some edits may remain. The default
`read_only` mode refuses staging calls.

## `workspace`

The workspace: files, declarations, diagnostics; `ws` too.

- `edits: edits`: The staged edit set of this run.

### `workspace.files`

`files(glob: str = "**", *, limit: int = 1000) -> Page[file]` (stable)

The source files whose workspace path matches, in path order.

- `glob`: A glob over workspace paths; `*` stays in its directory and
  `**` crosses them.
- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when a glob is malformed.
- Fails when `limit` is below 1.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
workspace.files("src/**/*.java", limit = 10)
```

### `workspace.file`

`file(path: str, /) -> file | None` (stable)

The source file at a workspace path, or `None`.

- `path`: A workspace-relative path or mapped absolute client path.
- Fails when the attachment refuses the path.

Limits: 100 ticks, and one per item returned.

```python
workspace.file("src/p/Shape.java")
```

### `workspace.find`

`find(target: str, /, *, limit: int = 1000) -> Page[Declaration]`
(stable)

The declarations a target selects, in path order.

- `target`: A name, `Type#member`, `path::name` or `path:line:column`.
- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when the target is malformed.
- Fails when the attachment refuses the target path.
- Fails when `limit` is below 1.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
workspace.find("p.Shape#area")
```

### `workspace.symbols`

`symbols(query: str, /, *, limit: int = 1000) -> Page[Declaration]`
(stable)

The declarations whose names match, best first.

- `query`: Part of a name, matched as an editor's workspace symbol
  search does.
- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when `limit` is below 1.

Limits: At most 256 matches; `total` counts all. 100 ticks, and one per
item.

```python
workspace.symbols("Shape")
```

### `workspace.diagnostics`

`diagnostics(paths: list[str] = [], *, overlays: list[dict] = [], limit: int = 1000) -> Page[Diagnostic]`
(stable)

The diagnostics of the files the globs match, as
`vlie check --format json` prints them, without `codeActions`.

- `paths`: Globs of the files to check; none means every file, or with
  `overlays` the proposed files and their dependents in the working set.
- `overlays`: Proposed file texts, each a `{"path": str, "text": str}`
  dict or struct, checked against saved files in a private snapshot
  without writing to disk.
- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when a glob is malformed.
- Fails when an overlay is malformed, outside the root, not
  `.java`/`.kt`, over the size limit, or combined with `base`.
- Fails when `limit` is below 1.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
workspace.diagnostics(["src/**"])
```

## `edits`

Staged transform edits.

### `edits.rename`

`rename(declaration: Declaration, new_name: str, /) -> None`
(experimental)

Rename a declaration and its uses.

- `declaration`: The declaration to rename.
- `new_name`: Its new name.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
ctx.edits.rename(ctx.find('p.Shape#area').items[0], 'surface')
```

### `edits.move_package`

`move_package(file: file, package: str, /) -> None` (experimental)

Change a file's package.

- `file`: A source file.
- `package`: The new package.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
ctx.edits.move_package(ctx.file('src/p/Shape.java'), 'newpkg')
```

### `edits.add_import`

`add_import(file: file, name: str, /) -> None` (experimental)

Add an import.

- `file`: A source file.
- `name`: The dotted import path.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
ctx.edits.add_import(ctx.file('src/p/Shape.java'), 'java.util.Map')
```

### `edits.remove_import`

`remove_import(file: file, name: str, /) -> None` (experimental)

Remove an import.

- `file`: A source file.
- `name`: The dotted import path.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
ctx.edits.remove_import(ctx.file('src/p/Shape.java'), 'java.util.List')
```

### `edits.replace`

`replace(location: Location, text: str, /) -> None` (experimental)

Replace source text.

- `location`: A host-issued source location.
- `text`: The source text.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
ctx.edits.replace(ctx.find('p.Shape').items[0].location, 'Form')
```

### `edits.insert_before`

`insert_before(location: Location, text: str, /) -> None` (experimental)

Insert before a location.

- `location`: A host-issued source location.
- `text`: The source text.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
ctx.edits.insert_before(ctx.find('p.Shape').items[0].location, '/* note */ ')
```

### `edits.insert_after`

`insert_after(location: Location, text: str, /) -> None` (experimental)

Insert after a location.

- `location`: A host-issued source location.
- `text`: The source text.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
ctx.edits.insert_after(ctx.find('p.Shape').items[0].location, ' /* note */')
```

### `edits.delete`

`delete(location: Location, /) -> None` (experimental)

Delete source text.

- `location`: A host-issued source location.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
ctx.edits.delete(ctx.find('p.Shape').items[0].location)
```

### `edits.next_pass`

`next_pass() -> None` (experimental)

Request another pass on the staged output.

- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
ctx.edits.next_pass()
```

## `tx`

Transaction staging.

### `tx.replace`

`replace(path: str, start: int, end: int, text: str, /) -> None`
(experimental)

Replace a half-open UTF-8 byte range in the original snapshot.

- `path`: A workspace source path.
- `start`: Inclusive start in the original snapshot before staging.
- `end`: Exclusive end in the original snapshot before staging.
- `text`: Replacement text.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.replace('src/p/Shape.java', 0, 0, '// note\n')
```

### `tx.replace_lines`

`replace_lines(path: str, start: int, end: int, text: str, /) -> None`
(experimental)

Replace whole lines (one-based, end exclusive) in the original snapshot.

- `path`: A workspace source path.
- `start`: Inclusive start in the original snapshot before staging.
- `end`: Exclusive end in the original snapshot before staging.
- `text`: Replacement text.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.replace_lines('src/p/Shape.java', 1, 2, 'package p;\n')
```

### `tx.insert`

`insert(path: str, offset: int, text: str, /) -> None` (experimental)

Insert at a UTF-8 byte offset in the original snapshot.

- `path`: A workspace source path.
- `offset`: A UTF-8 byte offset in the original snapshot before staging.
- `text`: Replacement text.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.insert('src/p/Shape.java', 0, '// note\n')
```

### `tx.delete`

`delete(path: str, start: int, end: int, /) -> None` (experimental)

Delete a half-open UTF-8 byte range in the original snapshot.

- `path`: A workspace source path.
- `start`: Inclusive start in the original snapshot before staging.
- `end`: Exclusive end in the original snapshot before staging.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.delete('src/p/Shape.java', 0, 0)
```

### `tx.create_file`

`create_file(path: str, text: str, /) -> None` (experimental)

Create a source file.

- `path`: A workspace source path.
- `text`: Replacement text.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.create_file('New.java', 'class New {}')
```

### `tx.delete_file`

`delete_file(path: str, /) -> None` (experimental)

Delete a source file.

- `path`: A workspace source path.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.delete_file('src/p/Shape.java')
```

### `tx.rename_file`

`rename_file(path: str, new_name: str, /, *, update_references: bool = True) -> None`
(experimental)

Rename a file.

- `path`: A workspace source path.
- `new_name`: Name in the same directory.
- `update_references`: Update references to the renamed file.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.rename_file('src/p/Shape.java', 'Form.java')
```

### `tx.rename_symbol`

`rename_symbol(target: str, new_name: str, /) -> None` (experimental)

Rename a declaration and its references.

- `target`: A unique declaration target.
- `new_name`: The new name.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.rename_symbol('p.Shape#area', 'surface')
```

### `tx.change_signature`

`change_signature(target: str, /, *, name: None | str = None, return_type: None | str = None, access: None | str = None, parameters: None | list[str] | tuple[str, ...] = None, throws: None | list[str] | tuple[str, ...] = None, keep_delegating_overload: bool = False, side_effects: str = "keep") -> None`
(experimental)

Change a Java method or constructor with its overrides and every Java
and Kotlin call.

- `target`: A unique declaration target.
- `name`: New method name.
- `return_type`: New return type, or `void`.
- `access`: `public`, `protected`, `package` or `private`.
- `parameters`: The whole new list. `#0` keeps an old parameter by
  index, `#0 :name` renames it, `#0 Type name` retypes it, and
  `Type name = value` adds one with the argument every call passes. One
  left out is removed.
- `throws`: The whole new exception list.
- `keep_delegating_overload`: Keep the old signature as an overload and
  leave its uses alone.
- `side_effects`: What becomes of a removed argument with side effects:
  `keep` it as a statement, `drop` it, or `refuse`.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.change_signature('p.Shape#area', parameters=['#0', 'int times = 1'])
```

### `tx.add_parameter`

`add_parameter(target: str, index: int, parameter: str, /) -> None`
(experimental)

Add a defaulted parameter to a Kotlin function and update its Java
calls.

- `target`: A unique declaration target.
- `index`: Zero-based position of the new parameter.
- `parameter`: A Kotlin parameter with its type and default value.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.add_parameter('q.caller', 0, 'side: Int = 1')
```

### `tx.apply_code_action`

`apply_code_action(code_action_id: str, /) -> None` (experimental)

Apply a `quickfix` code action.

- `code_action_id`: A unique offered `quickfix` code action identifier.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.apply_code_action('fix-it')
```

### `tx.format`

`format(paths: list[str], /) -> None` (experimental)

Format the staged text of existing snapshot files.

- `paths`: Existing snapshot source paths.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.format(['src/p/Shape.java'])
```

### `tx.organize_imports`

`organize_imports(paths: list[str], /) -> None` (experimental)

Organize imports in the staged text of existing snapshot files.

- `paths`: Existing snapshot source paths.
- Fails when the primitive is refused.

Limits: 100 ticks, plus one per edit and replacement byte.

```python
tx.organize_imports(['src/p/Shape.java'])
```

### `tx.check`

`check(paths: list[str] = [], *, limit: int = 1000) -> Page[Diagnostic]`
(experimental)

Check diagnostics on the current staged state in an isolated overlay
snapshot.

- `paths`: Globs of the files to check; empty checks staged files and
  their dependents in the working set.
- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when a glob is malformed.
- Fails when `limit` is below 1.
- Fails when staged edits conflict or cannot be merged.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
tx.check(['src/p/Shape.java'])
```

## `file`

A source file and what is in it.

- `path: str`: Its workspace path.
- `language: str`: `java`, `kotlin` or `kotlin_script`.

### `file.declarations`

`declarations() -> list[Declaration]` (stable)

Every declaration of the file, in source order.

Limits: 100 ticks, and one per item returned.

```python
workspace.file("src/p/Shape.java").declarations()
```

### `file.outline`

`outline() -> list[OutlineEntry]` (stable)

The file's declarations as a tree.

Limits: 100 ticks, and one per item returned.

```python
workspace.file("src/p/Shape.java").outline()
```

### `file.diagnostics`

`diagnostics() -> list[Diagnostic]` (stable)

The file's diagnostics, as `vlie check` reports them.

Limits: 100 ticks, and one per item returned.

```python
workspace.file("src/p/Shape.java").diagnostics()
```

### `file.node_at`

`node_at(location: Location | tuple, /) -> Node | None` (stable)

The innermost syntax node there.

- `location`: A location in this file, a `(line, column)` pair counted
  from 1, or the `start` of a diagnostic's range.
- Fails when a `location` that is in another file or outside this one.

Limits: 100 ticks, and one per item returned.

```python
workspace.file("src/p/Shape.java").node_at((8, 5))
```

### `file.type_at`

`type_at(location: Location | tuple, /) -> TypeRef | None` (stable)

The type of the expression or declaration there.

- `location`: A location in this file, a `(line, column)` pair counted
  from 1, or the `start` of a diagnostic's range.
- Fails when a `location` that is in another file or outside this one.

Limits: 100 ticks, and one per item returned.

```python
workspace.file("src/p/Shape.java").type_at((8, 52))
```

### `file.resolve`

`resolve(location: Location | tuple, /) -> list[Declaration]` (stable)

The declarations the name there refers to.

- `location`: A location in this file, a `(line, column)` pair counted
  from 1, or the `start` of a diagnostic's range.
- Fails when a `location` that is in another file or outside this one.

Limits: 100 ticks, and one per item returned.

```python
workspace.file("src/p/Shape.java").resolve((8, 52))
```

### `file.completions`

`completions(location: Location | tuple, /) -> Completions`
(experimental)

The completions there, best first.

- `location`: A location in this file, a `(line, column)` pair counted
  from 1, or the `start` of a diagnostic's range.
- Fails when a `location` that is in another file or outside this one.

Limits: 100 ticks, and one per item returned.

```python
workspace.file("src/p/Shape.java").completions((8, 52))
```

### `file.code_actions`

`code_actions(diagnostic: Diagnostic, /) -> list[CodeAction]` (experimental)

The `quickfix` code actions of one of the file's diagnostics.

- `diagnostic`: One of this file's diagnostics.
- Fails when the diagnostic is another file's or is gone.

Limits: 100 ticks, and one per item returned.

```python
workspace.file("src/p/Shape.java").code_actions(workspace.file("src/p/Shape.java").diagnostics()[0])
```

## `Declaration`

Any declaration; see its `kinds`.

- `kind: str`: `class`, `method`, `parameter` and so on.
- `name: str`: Its name.
- `target: str | None`: Text that selects it in a later run.
- `location: Location | None`: Where its name is.
- `language: str`: `java`, `kotlin`, `kotlin_script` or `unknown`.
- `owner: Declaration | None`: What it is declared in or is a part of.
- `type: TypeRef | None`: Its declared or inferred type.

### `Declaration.refs`

`refs(*, limit: int = 1000) -> Page[Reference]` (stable)

Its references, the declaration itself left out.

- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when `limit` is below 1.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
workspace.find("p.Shape#area").items[0].refs()
```

### `Declaration.impls`

`impls(*, limit: int = 1000) -> Page[Declaration]` (stable)

The types that extend it, or the members that override it.

- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when `limit` is below 1.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
workspace.find("p.Shape#area").items[0].impls()
```

### `Declaration.callers`

`callers(*, limit: int = 1000) -> Page[Call]` (stable)

The declarations that call it, with the call sites.

- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when `limit` is below 1.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
workspace.find("p.Shape#area").items[0].callers()
```

### `Declaration.callees`

`callees(*, limit: int = 1000) -> Page[Call]` (stable)

The declarations it calls, with the call sites.

- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when `limit` is below 1.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
workspace.find("p.Shape#twice").items[0].callees()
```

### `Declaration.supertypes`

`supertypes(*, limit: int = 1000) -> Page[Declaration]` (stable)

A type's direct supertypes.

- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when the declaration isn't a type.
- Fails when `limit` is below 1.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
workspace.find("p.Square").items[0].supertypes()
```

### `Declaration.subtypes`

`subtypes(*, limit: int = 1000) -> Page[Declaration]` (stable)

A type's direct subtypes.

- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when the declaration isn't a type.
- Fails when `limit` is below 1.

Limits: At most `limit` items, with `total` and `truncated`; 100 ticks,
and one per item returned.

```python
workspace.find("p.Shape").items[0].subtypes()
```

### `Declaration.hover`

`hover() -> str | None` (stable)

The hover text the editor shows, as Markdown.

Limits: 100 ticks, and one per item returned.

```python
workspace.find("p.Shape#area").items[0].hover()
```

## `Node`

A syntax node or token of one file.

- `kind: str`: The syntax kind.
- `text: str`: Its text, with the space before it.
- `text_range: TextRange`: Its byte range in the file.
- `location: Location`: Where it is.
- `is_token: bool`: Whether it is a token.
- `parent: Node | None`: The node around it.
- `children: list[Node]`: Its nodes and tokens, in order.

## `Diagnostic`

A diagnostic of `vlie check`; see `file.code_actions`.

- `file: str`: The workspace path.
- `range: Range`: Where it is, in UTF-16 units from 0.
- `severity: str`: `error`, `warning`, `information` or `hint`.
- `code: str`: The diagnostic code.
- `message: str`: The message.
- `tags: list[str]`: `unnecessary` or `deprecated`.
- `relatedInformation: list[RelatedInformation]`: Other places that
  explain it.
- `rule: str | None`: The javac lint category.
- `reportedAt: Position`: Where javac reports it, when that isn't the
  start.
- `module: str`: The build module, for one of a whole compilation.

## `global`

The global functions: `api`, `skills` and `rename_preview`.

### `global.rename_preview`

`rename_preview(declaration: Declaration, new_name: str, /, *, limit: int = 1000) -> RenamePreview`
(experimental)

What a rename would change, applying nothing.

- `declaration`: What to rename.
- `new_name`: The new simple name.
- `limit`: The most items returned, at least 1; `total` still counts all
  of them.
- Fails when the declaration is a library's.
- Fails when the rename is refused, as for a name that isn't an
  identifier.
- Fails when `limit` is below 1.

Limits: At most `limit` edits and `limit` moves, with their totals.

```python
rename_preview(workspace.find("p.Shape#area").items[0], "surface")
```

### `global.skills`

`skills(name: str = ..., /, *, search: str = ...) -> dict | list | str`
(stable)

Lists, reads or searches the Agent Skills embedded in the binary.

- `name`: A skill, reference path or section returned by skills.
- `search`: English keywords or a prompt; search in English even when
  the user writes in another language.
- Fails when unknown name.
- Fails when both name and search given.

Limits: At most five search matches; weak matches retain their scores.

```python
skills()
```

### `global.api`

`api(name: any = ..., /, *, search: str = ...) -> dict` (stable)

Describes the script API: `api()` the areas and types, `api(name)` one
of them.

- `name`: A name such as `ws.find`, or any other value to describe its
  type; `api("str")` describes strings.
- `search`: English words or a prompt to rank names and descriptions.
- Fails when `name` names nothing.
- Fails when both `name` and `search` are given.

Limits: `api()` renders to at most 2,000 characters, an area or search
to 6,000, one call, field or type to 3,000.

```python
api("ws.find")
```

## `arg`

The argument types a script declares in `ARGS`.

### `arg.string`

`string(*, doc: str, default: any = ...) -> ArgSpec` (stable)

A string argument.

- `doc`: What the argument is, in one line.
- `default`: Its value when none is given; without one the argument is
  required.
- Fails when the default isn't a JSON value.

Limits: None.

```python
arg.string(doc = "What it is.")
```

### `arg.int`

`int(*, doc: str, default: any = ...) -> ArgSpec` (stable)

An integer argument.

- `doc`: What the argument is, in one line.
- `default`: Its value when none is given; without one the argument is
  required.
- Fails when the default isn't a JSON value.

Limits: None.

```python
arg.int(doc = "What it is.")
```

### `arg.bool`

`bool(*, doc: str, default: any = ...) -> ArgSpec` (stable)

A `True` or `False` argument.

- `doc`: What the argument is, in one line.
- `default`: Its value when none is given; without one the argument is
  required.
- Fails when the default isn't a JSON value.

Limits: None.

```python
arg.bool(doc = "What it is.")
```

### `arg.list`

`list(*, doc: str, default: any = ...) -> ArgSpec` (stable)

A list of strings.

- `doc`: What the argument is, in one line.
- `default`: Its value when none is given; without one the argument is
  required.
- Fails when the default isn't a JSON value.

Limits: None.

```python
arg.list(doc = "What it is.")
```

### `arg.path`

`path(*, doc: str, default: any = ...) -> ArgSpec` (stable)

A path inside the workspace, including mapped absolute client paths.

- `doc`: What the argument is, in one line.
- `default`: Its value when none is given; without one the argument is
  required.
- Fails when the default isn't a JSON value.
- Fails when the attachment refuses the path.

Limits: None.

```python
arg.path(doc = "What it is.")
```

### `arg.target`

`target(*, doc: str, default: any = ...) -> ArgSpec` (stable)

A declaration target, which arrives as the declaration.

- `doc`: What the argument is, in one line.
- `default`: Its value when none is given; without one the argument is
  required.
- Fails when the default isn't a JSON value.
- Fails when the attachment refuses the target path.

Limits: None.

```python
arg.target(doc = "What it is.")
```

### `arg.enum`

`enum(values: list[str], /, *, doc: str, default: any = ...) -> ArgSpec`
(stable)

One of some words.

- `values`: The words it accepts.
- `doc`: What the argument is, in one line.
- `default`: Its value when none is given; without one the argument is
  required.
- Fails when the default isn't a JSON value.
- Fails when `values` is empty or repeats one.

Limits: None.

```python
arg.enum(["a", "b"], doc = "Which.")
```

## `ClassDecl`

A class, interface, enum, record, annotation or object.

It also has all that `Declaration` has.

- `modality: str`: `final`, `open`, `abstract` or `sealed`.
- `properties: list[PropertyDecl]`: Its Kotlin properties.
- `access: str`: `public`, `protected`, `package`, `internal` or
  `private`.
- `modifiers: list[str]`: Its other written modifiers.
- `annotations: list[AnnotationDecl]`: The annotations written on it.
- `type_params: list[TypeParamDecl]`: Its type parameters.
- `fields: list[FieldDecl]`: Its fields.
- `record_components: list[ParamDecl]`: A record's components.
- `constructors: list[ConstructorDecl]`: Its constructors.
- `methods: list[MethodDecl]`: Its methods.
- `nested: list[Declaration]`: The types and type aliases declared in
  it.
- `enclosing: list[str]`: The names of the types around it.
- `package: str`: The file's package.
- `imports: list[ImportDecl]`: The imports of its file.
- `superclass: TypeRef | None`: The class it extends.
- `interfaces: list[TypeRef]`: The interfaces it names.

## `MethodDecl`

A method.

It also has all that `Declaration` has.

- `params: list[ParamDecl]`: Its parameters.
- `returns: TypeRef | None`: The written return type.
- `modality: str`: `final`, `open`, `abstract` or `sealed`.
- `receiver: TypeRef | None`: A Kotlin extension's receiver.
- `access: str`: `public`, `protected`, `package`, `internal` or
  `private`.
- `modifiers: list[str]`: Its other written modifiers.
- `annotations: list[AnnotationDecl]`: The annotations written on it.
- `type_params: list[TypeParamDecl]`: Its type parameters.
- `throws: list[TypeRef]`: The types its `throws` names.

## `ConstructorDecl`

A constructor.

It also has all that `Declaration` has.

- `params: list[ParamDecl]`: Its parameters.
- `access: str`: `public`, `protected`, `package`, `internal` or
  `private`.
- `annotations: list[AnnotationDecl]`: The annotations written on it.
- `type_params: list[TypeParamDecl]`: Its type parameters.
- `throws: list[TypeRef]`: The types its `throws` names.

## `FieldDecl`

A field.

It also has all that `Declaration` has.

- `access: str`: `public`, `protected`, `package`, `internal` or
  `private`.
- `modifiers: list[str]`: Its other written modifiers.
- `annotations: list[AnnotationDecl]`: The annotations written on it.
- `has_initializer: bool`: Whether it has an initializer.

## `PropertyDecl`

A Kotlin property.

It also has all that `Declaration` has.

- `receiver: TypeRef | None`: A Kotlin extension's receiver.
- `access: str`: `public`, `protected`, `package`, `internal` or
  `private`.
- `modality: str`: `final`, `open`, `abstract` or `sealed`.
- `modifiers: list[str]`: Its other written modifiers.
- `annotations: list[AnnotationDecl]`: The annotations written on it.
- `mutable: bool`: Whether it is a `var`.
- `has_initializer: bool`: Whether it has an initializer.

## `TypeAliasDecl`

A Kotlin type alias.

It also has all that `Declaration` has.

- `package: str`: The file's package.
- `access: str`: Its declared access.
- `modifiers: list[str]`: Its written modifiers.
- `annotations: list[AnnotationDecl]`: The annotations written on it.
- `type_params: list[TypeParamDecl]`: Its type parameters.
- `aliased: TypeRef`: The type it stands for, as written.

## `FunctionDecl`

A top-level Kotlin function.

It also has all that `Declaration` has.

- `package: str`: The file's package.
- `params: list[ParamDecl]`: Its parameters.
- `returns: TypeRef | None`: The written return type.
- `receiver: TypeRef | None`: A Kotlin extension's receiver.
- `access: str`: `public`, `protected`, `package`, `internal` or
  `private`.
- `modifiers: list[str]`: Its other written modifiers.
- `annotations: list[AnnotationDecl]`: The annotations written on it.
- `type_params: list[TypeParamDecl]`: Its type parameters.

## `EnumConstantDecl`

An enum constant.

It also has all that `Declaration` has.

- `annotations: list[AnnotationDecl]`: The annotations written on it.

## `ParamDecl`

A parameter or record component.

It also has all that `Declaration` has.

- `annotations: list[AnnotationDecl]`: The annotations written on it.

## `TypeParamDecl`

A type parameter.

It also has all that `Declaration` has.

- `bounds: list[TypeRef]`: Its bounds.

## `AnnotationDecl`

An annotation written on a declaration.

It also has all that `Declaration` has.

- `qualified_name: str | None`: The name its file's imports give it.
- `values: dict`: Each element's value by its name.

## `ImportDecl`

An import of a class's file.

It also has all that `Declaration` has.

- `path: str`: The dotted path, without `.*`.
- `static: bool`: Whether it is `import static`.
- `star: bool`: Whether it ends in `.*`.

## `LocalDecl`

A local variable or other declaration inside a body.

It also has all that `Declaration` has.

## `TypeRef`

A type as written; `kind` says which other fields it has.

- `kind: str`: `class`, `primitive`, `array`, `wildcard`,
  `intersection`, `function` or `other`.
- `name: str`: A `class` or `primitive`: the name as written.
- `args: list[TypeRef]`: A `class`: its type arguments.
- `nullable: str`: `unknown`, `nullable` or `not_null`.
- `element: TypeRef`: An `array`: what it holds.
- `bound: str | None`: A `wildcard`: `extends`, `super` or `None`.
- `type: TypeRef | None`: A `wildcard`: the bound's type.
- `types: list[TypeRef]`: An `intersection`: its types.
- `receiver: TypeRef | None`: A `function`: its receiver.
- `params: list[TypeRef]`: A `function`: its parameter types.
- `ret: TypeRef`: A `function`: its return type.
- `suspend: bool`: A `function`: whether it suspends.
- `function_kind: str`: A `function`: `function` or `reflective`.

## `Location`

A host-issued 1-based character range.

- `path: str`: The workspace path, or `vlie-lib:///...` in a library.
- `line: int`: The first line.
- `column: int`: The first column, in characters.
- `end_line: int`: The last line.
- `end_column: int`: The column past the end.

## `Range`

A diagnostic's range.

- `start: Position`: The first position.
- `end: Position`: The position past the last.

## `Position`

A position from 0, in UTF-16 units.

- `line: int`: The line.
- `character: int`: The column.

## `TextRange`

A range of bytes.

- `start: int`: The first byte.
- `end: int`: The byte past the last.

## `RelatedInformation`

Another place a diagnostic names.

- `file: str`: The workspace path.
- `range: Range`: Where it is.
- `message: str`: What is there.

## `Page`

Part of a longer answer.

- `items: list[any]`: The items.
- `total: int`: How many there are in all.
- `truncated: bool`: Whether some are left out.

## `Call`

One other end of a declaration's calls.

- `declaration: Declaration`: The caller, or the callee.
- `sites: list[Location]`: Where the calls are.
- `total: int`: How many calls there are.
- `truncated: bool`: Whether `limit` cut the sites.

## `Reference`

One reference to a declaration.

- `location: Location`: Where it is.
- `kind: str`: `read`, `write`, `import`, `type`, `operator` or
  `declaration`.

## `OutlineEntry`

One declaration of a file's outline.

- `name: str`: The declared name.
- `kind: str`: Its kind, as a declaration's `kind`.
- `location: Location`: Where the name is.
- `deprecated: bool`: Whether it is deprecated.
- `children: list[OutlineEntry]`: The declarations inside it.

## `Completions`

The answer of `file.completions`.

- `items: list[Completion]`: The completions, best first.
- `incomplete: bool`: Whether typing more gives others.

## `Completion`

One completion.

- `label: str`: What the editor lists.
- `kind: str`: What it completes to, such as `method`.
- `detail: str | None`: Its signature or type.
- `insert: str | None`: The text inserted, when it isn't the label.
- `import_name: str | None`: The name it would import.
- `deprecated: bool`: Whether it is deprecated.

## `CodeAction`

One `quickfix` code action of a diagnostic.

- `id: str`: The stable identifier of the code action, such as
  `add-import:java.util.List`.
- `title: str`: What it does.
- `edit: struct`: The LSP `WorkspaceEdit`: UTF-16 text edits by file
  URI.

## `RenamePreview`

What `rename_preview` would change.

- `edits: list[TextEdit]`: The text edits, in path and position order.
- `total_edits: int`: How many edits there are.
- `moves: list[FileMove]`: The files that would be renamed.
- `total_moves: int`: How many moves there are.
- `truncated: bool`: Whether `limit` cut either list.

## `TextEdit`

One edit of a rename.

- `location: Location`: What is replaced.
- `new_text: str`: What replaces it.

## `FileMove`

One file a rename would rename.

- `path: str`: The file's workspace path.
- `new_name: str`: Its new file name.

## `ArgSpec`

One argument's declaration, a value of `ARGS`.
