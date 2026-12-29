//! verdict: kotlinc 2.4.20 reject h=979f96218910b093 CLASSIFIER_REDECLARATION@4:7 CLASSIFIER_REDECLARATION@7:7
// ===== file: a.kt =====
package a
class C
// ===== file: b.kt =====
package a
class C
// ===== file: main.kt =====
import a.C
//~^ K03007 continues-after-ambiguous

fun use(c: C): C = c
