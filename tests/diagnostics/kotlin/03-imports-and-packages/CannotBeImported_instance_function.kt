//! verdict: kotlinc 2.4.20 reject h=943a745fde952605 CANNOT_BE_IMPORTED@8:14
// ===== file: lib.kt =====
package a.b
class C {
    fun member() {}
}
// ===== file: main.kt =====
import a.b.C.member
//~^ K03003 instance-function
