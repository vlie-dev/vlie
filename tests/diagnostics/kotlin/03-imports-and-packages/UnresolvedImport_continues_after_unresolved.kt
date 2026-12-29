//! verdict: kotlinc 2.4.20 reject h=d5b7af3df6c423d8 UNRESOLVED_IMPORT@6:12
// ===== file: lib.kt =====
package a.b
class C
// ===== file: main.kt =====
import a.b.NoSuchType
//~^ K03001 continues-after-unresolved
import a.b.C

fun use(c: C): C = c
