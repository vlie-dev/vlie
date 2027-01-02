//! xlint: exports
//! kotlin-module-name: m
//! options: --add-reads m=ALL-UNNAMED
//! tests: J25021 kotlin-documented-annotation-alias
//! verdict: javac 27.0.1.1 accept h=ba00d081d8f28eb1 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@31:3
// ===== file: modulepath/kotlin.stdlib/module-info.java =====
// Javac resolves the module here; the compiler-provided standard library
// is on the class path and read through --add-reads.
module kotlin.stdlib {}
// ===== file: q/Notes.kt =====
// MODULE: :main ->
package q

import kotlin.annotation.MustBeDocumented as Show

@Show
annotation class Note

annotation class Decoration

@Decoration
annotation class Bare
// ===== file: module-info.java =====
// MODULE: :main ->
module m { requires kotlin.stdlib; exports p; }
// ===== file: p/C.java =====
// MODULE: :main ->
package p;

@q.Bare
@q.Note
//~^ J25021 kotlin-documented-annotation-alias
public class C {}
