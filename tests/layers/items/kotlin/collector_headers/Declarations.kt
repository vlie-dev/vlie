fun greet(name: String): String = "Hello, $name"
val PI: Double = 3.14
var count: Int = 0

enum class Direction { NORTH, SOUTH, EAST, WEST }
annotation class MyAnno
sealed class Result

class Foo {
    val x: Int = 0
    fun bar(): Unit {}
    companion object {
        val INSTANCE: Foo = Foo()
    }
}
class Outer {
    class Inner {}
}
class Last {}
