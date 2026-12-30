//! tests: K08001 class-reference-result
//! verdict: kotlinc 2.5.0 reject h=e677a194b975b1ec INITIALIZER_TYPE_MISMATCH@21:47 INITIALIZER_TYPE_MISMATCH@22:52 INITIALIZER_TYPE_MISMATCH@23:44 INITIALIZER_TYPE_MISMATCH@24:49
// `X::class` is a `KClass<X>` and `X::class.java` a `Class<X>`, for a nested
// and a qualified name too.
import kotlin.reflect.KClass

interface Greeter {
    fun greet(): String
}

class Outer {
    class Nested {
        fun hi(): String = ""
    }
}

fun <T> viaJava(c: Class<T>): T = TODO()
fun <T : Any> viaKotlin(c: KClass<T>): T = TODO()

fun test() {
    val a: Int = viaJava(Greeter::class.java).greet() //~ K08001
    val b: Int = viaJava(Outer.Nested::class.java).hi() //~ K08001
    val c: Int = viaKotlin(Greeter::class).greet() //~ K08001
    val d: Int = viaKotlin(Outer.Nested::class).hi() //~ K08001
    val e: String = viaJava(kotlin.String::class.java)
    val f: KClass<Greeter> = Greeter::class
    val g: Class<Greeter> = Greeter::class.java
}
