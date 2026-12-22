//! options: -Wextra
class Num {
    operator fun plusAssign(s: String) {}
    operator fun plus(n: Int): Num = this
}

fun rebind() {
    var n = Num()
    n += 1
//  ^ K29003 value-operator
}
