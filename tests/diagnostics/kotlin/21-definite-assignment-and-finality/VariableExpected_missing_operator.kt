class Box { fun plusAssign(x: Int) {} }
fun box(): Box = Box()

fun add() {
    box() += 1 //~ K21003 missing-operator
}
