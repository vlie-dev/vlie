class Box { operator fun plusAssign(x: String) {} }
fun box(): Box = Box()
operator fun Box.minusAssign(x: String) {}

fun add() {
    box() += 1 //~ K21003 incompatible-argument
    box() -= 1 //~ K21003 incompatible-extension-argument
}
