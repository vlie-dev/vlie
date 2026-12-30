//! tests: K20001 aliases-in-scope
//! expect: none
//! varies: cross-file package, named, renamed, qualified and star alias lookup
//! verdict: kotlinc 2.4.20 accept h=d9dde9e0aee1cf72
// ===== file: p/Aliases.kt =====
package p
typealias LocalDone = Unit
// ===== file: q/Aliases.kt =====
package q
typealias Done = Unit
// ===== file: s/Star.kt =====
package s
typealias StarDone = Unit
// ===== file: p/SamePackage.kt =====
package p
import q.Done
import q.Done as Complete
import s.*
fun samePackage(): LocalDone {}
fun explicit(): Done {}
fun renamed(): Complete {}
fun qualified(): q.Done {}
fun star(): StarDone {}
