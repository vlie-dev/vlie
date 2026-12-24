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
