//! verdict: kotlinc 2.4.20 reject h=eac31f16451f8004 UNSAFE_CALL@16:26
open class W { val next: W? = null }
class W1 : W()
class W2 : W()

fun walk(start: W?) {
    var current: W? = start
    while (current is W1 || current is W2) {
        current = current.next
    }
}

fun walkUnsafe(start: W?, again: Boolean) {
    var current: W? = start
    while (current is W1 || again) {
        current = current.next //~ K12004 nullable-disjunction
    }
}
