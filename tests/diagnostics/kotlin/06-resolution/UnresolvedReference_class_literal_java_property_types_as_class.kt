//! tests: K06004 class-literal-java-property-types-as-class
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=45bc39034a411827
// `X::class.java` is a `Class<X>` with no platform type in it, so a generic
// `create(Class<T>): T` infers a non-null `T`, as mockito's
// `mock(SomeType::class.java)` does.
interface Greeter {
    fun greet(): String
}

fun <T> create(c: Class<T>): T = TODO()

fun test() {
    val obj = create(Greeter::class.java)
    obj.greet()
}
