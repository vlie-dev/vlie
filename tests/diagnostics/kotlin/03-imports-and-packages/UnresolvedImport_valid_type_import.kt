//! verdict: kotlinc 2.5.0 accept h=d65ce70b46ec638c
//! tests: K03001 valid-type-import
//! expect: none
// ===== file: lib.kt =====
package a.b
class C
// ===== file: main.kt =====
import a.b.C

fun g(c: C) = c
