//! verdict: kotlinc 2.5.0 reject h=8c117107057fe89a UNRESOLVED_REFERENCE@12:14
// ===== file: q/Constructible.kt =====
package q

class Constructible
// ===== file: p/nested/Alias.kt =====
package p.nested

typealias Alias = q.Constructible
// ===== file: main.kt =====
fun call() {
    p.nested.missing() //~ K06004 absent-package-function
}
