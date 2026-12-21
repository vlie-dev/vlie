//! enable: K29001, K29002, K29003, K29004
class Num {
    operator fun plusAssign(s: String) {}
    operator fun plus(n: Int): Num = this
}

fun rebind() {
    var n = Num()
    n += 1
//  ^ K29003 value-operator
}
