//! expect: none
//! verdict: kotlinc 2.5.0 accept h=d118c064b30d73e4
// ===== file: q/Constructible.kt =====
package q

class Constructible
// ===== file: p/nested/Alias.kt =====
package p.nested

typealias Alias = q.Constructible
// ===== file: main.kt =====
import p.nested.*

fun call() {
    val made: q.Constructible = Alias()
}
