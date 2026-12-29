//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=c4a3d666ae6a3fb7 ASSIGNED_VALUE_IS_NEVER_READ@10:5
class Num {
    operator fun plusAssign(s: String) {}
    operator fun plus(n: Int): Num = this
}

fun rebind() {
    var n = Num()
    n += 1
//  ^ K29003 value-operator
}
