//! language-version: 2.1
//! kotlin-compiler: 2.1.10
//! tests: K22006 approximated-statement
//! verdict: kotlinc 2.1.10 reject h=ed4e18bde0045b8c NO_ELSE_IN_WHEN@13:37 NO_ELSE_IN_WHEN@18:5 NO_ELSE_IN_WHEN@23:5 NO_ELSE_IN_WHEN@28:5 NO_ELSE_IN_WHEN@33:5 NO_ELSE_IN_WHEN@38:5 NO_ELSE_IN_WHEN@43:5 NO_ELSE_IN_WHEN@48:25 NO_ELSE_IN_WHEN@53:5 NO_ELSE_IN_WHEN@58:5 NO_ELSE_IN_WHEN@63:5
// A declaration, a branch, an argument and an operator that takes any value
// approximate a captured type, and a parameter declared `out` isn't captured.
enum class Mode { READ, WRITE }
class Box<T>(val value: T)
class Producer<out T>(val value: T)
fun <T> same(value: T): T = value
fun <T> Box<out T>.projected(): T = value

fun used(box: Box<out Mode>): Int = when (box.value) { //~ K22006 approximated-statement
    Mode.READ -> 1
}
fun local(box: Box<out Mode>) {
    val mode = box.value
    when (mode) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
fun argument(box: Box<out Mode>) {
    when (same(box.value)) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
fun branch(box: Box<out Mode>, other: Mode, flag: Boolean) {
    when (if (flag) box.value else other) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
fun elvis(box: Box<out Mode?>, other: Mode) {
    when (box.value ?: other) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
fun asserted(box: Box<out Mode?>) {
    when (box.value!!) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
fun lambda(box: Box<out Mode>) {
    when (run { box.value }) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
fun loop(vararg modes: Mode) {
    for (mode in modes) when (mode) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
fun projected(box: Box<out Mode>) {
    when (box.projected()) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
fun covariant(producer: Producer<out Mode>) { //~ K09018
    when (producer.value) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
fun exact(box: Box<Mode>) {
    when (box.value) { //~ K22006 approximated-statement
        Mode.READ -> {}
    }
}
