data class Foo(val name: String)

fun main() {
    val foo = Foo("John")
    when (val (name) = foo) {
        is Foo -> bar(name)
        else -> bar("none")
    }
}

fun bar(x: Any) {}
