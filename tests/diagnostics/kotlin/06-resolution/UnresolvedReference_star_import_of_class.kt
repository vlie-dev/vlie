//! tests: K06004 star-import-of-class
//! verdict: kotlinc 2.4.20 reject h=b034397265e1e302 UNRESOLVED_REFERENCE@10:5 UNRESOLVED_REFERENCE@11:5
// ===== file: a.kt =====
// A star import of a class leaves its instance members out.
package lib
class C { fun inst(): Int = 1; val prop = 2 }
// ===== file: b.kt =====
package user
import lib.C.*
fun use() {
    inst() //~ K06004
    prop //~ K06004
}
