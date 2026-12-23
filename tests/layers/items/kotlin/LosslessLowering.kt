// Each construct keeps in the HIR what its source says.
interface Shape {
    fun area(): Int = 0
}

open class Base {
    open fun area(): Int = 1
    fun labeled(): String = super@Base.toString() + this@Base.area()
}

class Square : Base(), Shape {
    override fun area(): Int = super<Shape>.area() + super<Base>.area()
    fun labels(): Int = super<Shape>@Square.area() + super<Base>@Square.area() + this@Square.area()
}

fun typeArguments(): Any = listOf<Map<String, *>>().map<Any, Int> { 1 }

fun operators(a: Any, b: Any, n: Int): Any = if (a === b || a !== n && a == b) +n else 0..<n

fun conditions(x: Any, r: IntRange, n: Int) {
    when (val y = x) {
        is String, !is Int -> y
    }
    val inRange = when (n) {
        in r -> 1
        !in 0..9 -> 2
        else -> 3
    }
}

fun loops(xs: List<Pair<Int, Int>>) {
    outer@ for (n: Int in listOf(1)) continue@outer
    for ((a, b) in xs) println(a + b)
    val (c, d) = xs.first()
}

fun literals() {
    val f = here@{ return@here 1 }
    Array<Int>::class
    kotlin.String::class.java
}

fun locals() {
    fun <T : Any> List<T>.count(n: Int): Int = if (n == 0) 0 else count(n - 1)
    val g = fun String.(n: Int): Int = length + n
}
