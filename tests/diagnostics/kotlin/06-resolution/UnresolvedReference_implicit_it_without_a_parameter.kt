//! verdict: kotlinc 2.4.20 reject h=d52e8122bdcebed3 UNRESOLVED_REFERENCE@21:26 UNRESOLVED_REFERENCE@22:30 UNRESOLVED_REFERENCE@23:36 UNRESOLVED_REFERENCE@26:13 UNRESOLVED_REFERENCE@27:13 UNRESOLVED_REFERENCE@28:21 UNRESOLVED_REFERENCE@29:28 UNRESOLVED_REFERENCE@30:16 UNRESOLVED_REFERENCE@31:16
//! tests: K06004 implicit-it-without-a-parameter
class Box {
    fun size() = 1
}

fun interface Sizer {
    fun of(box: Box): Int
}

fun interface Total {
    fun of(left: Box, right: Box): Int
}

fun sized(sizer: Sizer) {}

fun total(total: Total) {}

fun later(task: () -> Unit) {}

val empty: () -> Int = { it.hashCode() } //~ K06004
val listed: () -> Int = { -> it.hashCode() } //~ K06004
val named: (Box) -> Int = { box -> it.size() } //~ K06004

fun calls() {
    later { it } //~ K06004
    later { it() } //~ K06004
    later { later { it } } //~ K06004
    total { left, right -> it } //~ K06004
    sized { it.missing() } //~ K06004
    Sizer { it.missing() } //~ K06004
}
