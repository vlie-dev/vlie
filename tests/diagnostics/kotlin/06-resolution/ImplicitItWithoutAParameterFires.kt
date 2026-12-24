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
