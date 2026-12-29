class Box
class Other
operator fun Other.plusAssign(x: Int) {}
fun box(): Box = Box()

fun add() {
    box() += 1 //~ K21003 unrelated-receiver
}
