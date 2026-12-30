//! tests: K11003 hidden-receiver-property-getter-sibling
//! at: K46001@51:33
//! verdict: kotlinc 2.4.20 accept h=e2066b87e4fb342e
// ===== file: api/ProtectedBuilder.kt =====
package api
open class ProtectedBuilder(protected val label: String)
// ===== file: api/JavaOwner.java =====
package api;
public class JavaOwner {
    protected String label;
    public java.util.Optional<String> getLabel() { return java.util.Optional.empty(); }
}
// ===== file: Use.kt =====
import api.JavaOwner
import api.ProtectedBuilder

interface Value<T> { fun get(): T }
class PrivateBuilder(private val label: String)
open class Base(private val label: String)

abstract class Parent {
    abstract val label: Value<String>
}

abstract class Child : Parent() {
    fun PrivateBuilder.construct(): String = label.get()
    fun ProtectedBuilder.construct(): String = label.get()

    fun local(): String {
        class Local(private val label: String) {
            fun own(): Char = label.get(0)
        }
        return with(Local("inner")) { label.get() }
    }

    fun anonymous(): String {
        val builder = object {
            private val label: String = "inner"
            fun own(): Char = label.get(0)
        }
        return with(builder) { label.get() }
    }
}

class Outer(val label: Value<String>) {
    inner class Inner : Base("inner") {
        fun read(): String = label.get()
    }
}

fun JavaOwner.read(): String? = label.get()

class LexicalBuilder(private val entry: String)
val entry: Value<String> get() = error("test")
fun LexicalBuilder.lexical(): String = entry.get()

open class GenericOuter<T>(private val value: Value<T>) {
    inner class Sub : GenericOuter<Int>(object : Value<Int> {
        override fun get(): Int = 0
    }) {
        fun read(): T = value.get()
    }
}
