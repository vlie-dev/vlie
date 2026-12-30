//! tests: K21002 compound-with-value-operator
class Num {
    operator fun plus(n: Int): Num = this
}

fun cannotReplace(o: Any, list: List<Int>) {
    val n = 1
    n += 1
 // ^ K21002
    val s = "hi"
    s += o
 // ^ K21002
    val custom = Num()
    custom += 1
 // ^ K21002
    val copy: List<Int> = list
    copy += 2
 // ^ K21002
}
