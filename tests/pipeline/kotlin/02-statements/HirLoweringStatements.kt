@file:A(1)

annotation class A(val v: Int)

@A(2)
fun top() {}

@A(3)
class AnnotatedHolder {
    @A(4)
    val p: Int = 0

    @A(5)
    fun m() {}
}

fun lambdaDestructuring(xs: List<Pair<Int, String>>) {
    xs.forEach { (a: /* c */ Int, b:
        String) -> a }
}

fun nestedWhenExpression(a: Int, b: Int) {
    when (when (a) { 1 -> 1 else -> 2 }) {
        when (b) { 1 -> 1 else -> 2 } -> {}
    }
}

fun forIterator(xs: List<Int>) {
    for (x in xs) {}
}
