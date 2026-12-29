//! verdict: kotlinc 2.4.20 reject h=0dae3f5ed9042e76 CONFLICTING_IMPORT@9:10 CONFLICTING_IMPORT@10:10 OVERLOAD_RESOLUTION_AMBIGUITY@13:12 OVERLOAD_RESOLUTION_AMBIGUITY@13:16
// ===== file: a.kt =====
package a
class C
// ===== file: b.kt =====
package b
class C
// ===== file: main.kt =====
import a.C
import b.C
//~^ K03005 continues-after-conflict

fun use(c: C): C = c
