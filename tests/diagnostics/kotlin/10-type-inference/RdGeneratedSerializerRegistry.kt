//! verdict: kotlinc 2.5.0 reject h=4b923c1d4b0868c2 CANNOT_INFER_PARAMETER_TYPE@22:5 CANNOT_INFER_PARAMETER_TYPE@23:5 CANNOT_INFER_PARAMETER_TYPE@35:5 CANNOT_INFER_PARAMETER_TYPE@35:19 CANNOT_INFER_PARAMETER_TYPE@36:5 CANNOT_INFER_PARAMETER_TYPE@36:19
//! at: K10003@35:5 K10003@35:19 K10003@36:5 K10003@36:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Marshaller<T: Any>
class LazyMarshaller<T: Any>(val id: Long, val classLoader: ClassLoader, val fqn: String): Marshaller<T>
interface Serializers { fun <T: Any> register(serializer: Marshaller<T>) }
object Owner {
    fun registerSerializersCore(serializers: Serializers) {
        val classLoader = javaClass.classLoader
        serializers.register(LazyMarshaller(123L, classLoader, "Type"))
    }
}

fun <T: Any> lazyMarshaller(): Marshaller<T> = error("")
fun <T: Any> absent() {}
fun joint(serializers: Serializers) {
    serializers.register(lazyMarshaller())
}
fun invalid() {
    LazyMarshaller(0L, Owner.javaClass.classLoader, "Type") //~ K10003
    absent() //~ K10003
    println("done")
}

class Box<T>
fun <T: Any> acceptBox(box: Box<T>) {}
fun <T> unconstrained(box: Box<T>) {}
fun <T: Any> contravariant(box: Box<in T>) {}
fun <T: CharSequence?> acceptNullableBound(box: Box<T>) {}
fun comparisons() {
    acceptBox(Box())
    acceptNullableBound(Box())
    unconstrained(Box())
    contravariant(Box())
}
