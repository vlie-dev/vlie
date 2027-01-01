# Java support

Vlie analyzes, formats, and navigates Java 8 through Java 27, including
Java 25 compact source files, module imports, and flexible constructor
bodies. Version checks and code actions follow each compilation's
declared source level and recorded `javac` options (including the class
output directory required by `-m` or `--module`).

## Analysis and cross-language interop

- **Compiler-oracle parity:** Vlie compares selected diagnostic cases
  against `javac` in its compiler-oracle suite. See the
  [project record](https://github.com/vlie-dev/vlie/blob/main/project/README.md)
  for detailed coverage.
- **Kotlin interop:** Java callers resolve Kotlin `internal` member
  functions and property accessors under their JVM module-suffixed names
  when the owning Kotlin module name is known. Go to definition, find
  references, rename (preserving the suffix on Java uses), and
  changed-file checks follow these names.
- **Library archives:** find references, reference code lenses, and
  incoming call hierarchy aggregate Java and Kotlin uses of the same JVM
  library member across compilation-specific archive copies.
- **Overload candidates:** when a call is ambiguous or has no applicable
  overload, go to definition offers the candidate overloads.

## Editor features

- **Progressive highlighting:** syntax highlighting starts as soon as a
  file parses and gains semantic detail as the workspace and classpath
  load.
- **Documentation on hover:** hover and signature help show Javadoc from
  attached library sources, including the JDK source archive.
- **Resilient outlines:** while editing, the document outline retains
  later class members even when a missing closing brace leaves an
  earlier body open before a member with an access modifier.
- **Code lenses:** reference and implementation counts appear on
  declarations (editors request a fresh lens list after a declaration
  moves or is deleted).
- **Color previews:** editor color previews recognize constant Android
  and Compose color calls.
- **Formatting and imports:** see [Configuration](../configuration.md)
  and [Code actions and refactoring](../refactoring.md).
