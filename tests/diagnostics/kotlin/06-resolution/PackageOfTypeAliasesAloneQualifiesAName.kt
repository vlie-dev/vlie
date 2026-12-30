//! expect: none
//! verdict: kotlinc 2.5.0 accept h=ba3e617e600aeb3d
// ===== file: q/Registry.kt =====
package q

object Registry
// ===== file: p/nested/Alias.kt =====
package p.nested

typealias Alias = q.Registry
// ===== file: main.kt =====
fun read() {
    val registry: q.Registry = p.nested.Alias
}
