class Box { fun plusAssign() {} }
fun box(): Box = Box()

fun add() {
    box() += 1 //~ K21003 wrong-arity
}
