//! tests: K08001 generic-local-class-nullable-supertype-arg
//! verdict: kotlinc 2.5.0 reject h=ec1a23942d0e7aa2 INITIALIZER_TYPE_MISMATCH@7:26
open class Box<V>(val value: V)

fun test() {
    class Local<T> : Box<T?>(null)
    val b: Box<String> = Local<String>() //~ K08001 generic-local-class-nullable-supertype-arg
    val ok: Box<String?> = Local<String>()
    println(b.value)
    println(ok.value)
}
