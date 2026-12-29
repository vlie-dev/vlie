//! verdict: kotlinc 2.4.20 accept h=b889ff7c2a44d8dc
//! tests: K06004 explicit-import-beats-own-package-top-level
//! expect: none
// ===== file: a/A.kt =====
package a

class Imported {
    fun onlyImported(): Int = 1
}

val x: Imported = Imported()

fun g(): Imported = Imported()
// ===== file: p/P.kt =====
package p

import a.x
import a.g

class Own

// An explicit import outranks the declarations of the importing package,
// the importing file's own included, so `x` and `g` are `a`'s.
val x: Own = Own()

fun g(): Own = Own()

fun f(): Int = x.onlyImported()

fun h(): Int = g().onlyImported()
