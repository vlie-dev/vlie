//! verdict: kotlinc 2.4.20 reject h=8c09e84fd2f8aa18 CANNOT_BE_IMPORTED@8:14
// ===== file: lib.kt =====
package a.b
class C {
    fun member() {}
}
// ===== file: main.kt =====
import a.b.C.member
//~^ K03003 continues-after-cannot-import
import a.b.C

fun use(c: C): C = c
