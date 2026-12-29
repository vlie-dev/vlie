//! verdict: kotlinc 2.4.20 accept h=298686d636b05480
//! tests: K03002 star-import-package
//! expect: none
// ===== file: lib.kt =====
package a.b
class C
// ===== file: main.kt =====
import a.b.*

fun use(c: C): C = c
