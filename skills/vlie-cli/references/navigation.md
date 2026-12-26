# Navigation and symbols

Use semantic queries to find declarations and usages in Java and Kotlin,
including references across languages. Run from the workspace root.

## Targets

Use a qualified name such as `geometry.Circle`, a member
`geometry.Circle#perimeter`, or a parameter list such as
`geometry.Circle#perimeter(int)` to distinguish overloads. A unique
simple name or file-qualified name (`src/Circle.java::Circle`) also
works. For a local or a use site, use a workspace-relative position such
as `src/Circle.java:12:5` with one-based lines and Unicode scalar
columns. Quote targets containing shell punctuation. If an ambiguous
query lists candidate targets, copy the exact canonical target and
retry.

## Follow the code

```sh
vlie def 'geometry.Circle#perimeter()'
vlie type-def 'geometry.Circle#perimeter()'
vlie impls geometry.Circle
vlie refs 'geometry.Circle#perimeter()'
vlie hierarchy 'geometry.Circle#perimeter()' --call --in
vlie hierarchy geometry.Circle --type --out
```

These queries locate declarations, declared types, implementations,
references, callers and supertypes. Use outgoing calls for callees and
incoming type hierarchy for subtypes. Results are immediate neighbors;
follow a returned target to explore the next level.

## Inspect declarations and expressions

```sh
vlie symbols Circle
vlie symbols Circle --scope deps
vlie outline src/main/java/geometry/Circle.java
vlie hover 'geometry.Circle#perimeter()'
vlie type-at 'src/main/java/geometry/Circle.java:12:5'
```

Use symbols to discover declarations, including library declarations
with `--scope deps`. Use outline for a file's structure, hover for
signatures and documentation, and type-at for inferred or declared
types. Use the omission notice to decide whether to narrow a list or
increase its limit. An empty symbol search is successful; a missing
declaration target exits `3`. Ambiguous direct navigation exits `2` and
lists the candidates.
