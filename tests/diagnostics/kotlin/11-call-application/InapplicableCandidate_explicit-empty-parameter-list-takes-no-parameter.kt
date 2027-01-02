//! verdict: kotlinc 2.5.0 reject h=19a119c61ab0dd5e INITIALIZER_TYPE_MISMATCH@19:26 UNRESOLVED_REFERENCE@23:19 ARGUMENT_TYPE_MISMATCH@28:9 UNRESOLVED_REFERENCE@28:14 ARGUMENT_TYPE_MISMATCH@29:11 UNRESOLVED_REFERENCE@29:16 ARGUMENT_TYPE_MISMATCH@30:25 UNRESOLVED_REFERENCE@30:33
//! tests: K11003 explicit-empty-parameter-list-takes-no-parameter
class Box {
    fun size() = 1
}

fun interface Sizer {
    fun of(box: Box): Int
}

fun one(use: (Box) -> Int) {}

fun sized(sizer: Sizer) {}

fun pick(use: (Box) -> Int): Int = 1

fun pick(use: () -> Int): String = ""

val listed: (Box) -> Int = { -> 1 } //~ K08001

fun overloads() {
    pick { -> 1 }.length
    pick { -> 1 }.missing() //~ K06004
    pick { box -> 1 }.plus(1)
}

fun outerIt(names: List<String>) {
    one { -> it } //~ K06004
    sized { -> it } //~ K06004
    names.forEach { one { -> it.missing() } } //~ K06004
}
//~^^^^ K11003
//~^^^^ K11003
//~^^^^ K11003
