//! expect: none
//! verdict: kotlinc 2.5.0 accept h=44e73921076dd7fd
// ===== file: q/Constructible.kt =====
package q

class Constructible
// ===== file: p/nested/Alias.kt =====
package p.nested

typealias Alias = q.Constructible
// ===== file: main.kt =====
fun call() {
    val made: q.Constructible = p.nested.Alias()
    val above: q.Constructible = p.nested.Alias()
}
