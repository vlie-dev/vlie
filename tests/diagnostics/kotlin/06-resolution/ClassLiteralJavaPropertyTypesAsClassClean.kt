// `X::class.java` is Kotlin's own documented equivalent of Java's `X.class`
// (kotlinc specializes this exact idiom at compile time): it must type as
// `Class<X>`, not fall through to ordinary method-reference/field-access
// machinery, which has no real model of `kotlin.reflect.KClass` — `X::class`
// alone mints a bogus method-reference to a nonexistent method literally
// named "ref". Without this, `create(Greeter::class.java)` (a generic
// `create(Class<T>): T`) had nothing to infer `T` from — mockito's own
// `mock(SomeType::class.java)` idiom, the single largest remaining
// false-positive source in mockito's own Kotlin test suite before this fix.
interface Greeter {
    fun greet(): String
}

fun <T> create(c: Class<T>): T = TODO()

fun test() {
    val obj = create(Greeter::class.java)
    obj.greet()
 // ^^^^^^^^^^^ K46001
}
