//! verdict: kotlinc 2.4.20 reject h=8e79dc80bf04d0bc PACKAGE_CANNOT_BE_IMPORTED@6:10
// ===== file: lib.kt =====
package a.b
class C
// ===== file: main.kt =====
import a.b
//~^ K03002 continues-after-package-import
import a.b.C

fun use(c: C): C = c
