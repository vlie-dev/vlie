//! tests: K06009 class-name-companion-callbacks-and-java-getters
//! verdict: kotlinc 2.4.20 accept h=09c255d258869995
//! expect: none
// ===== file: J.java =====
import kotlin.jvm.functions.Function0;

public class J {
    public static Function0<String> factory;
    public static void take(String value) {}
    public int getValue() { return 1; }
    public int getShadowed() { return 1; }
    public Function0<String> getSupplier() { return null; }
}
// ===== file: a.kt =====
// A lambda through a class's name takes its parameters from what the companion
// object declares, and the companion is read as any value is.
class C {
    fun run(f: (Int) -> Int): Int = f(1)
    fun make(x: Int): Int = x
    companion object : J() {
        fun run(f: (String) -> Int): Int = f("x")
        val make: ((String) -> Int) -> Int = { it("x") }
        private val shadowed: Int = 1
        private val hidden: Int = 1
    }
}
val C.Companion.hidden: String get() = ""
class D { companion object }
fun D.Companion.each(f: (String) -> Int): Int = f("x")
class Holder { companion object { val name: String? = "" } }

fun callbacks(): Int = C.run { it.length } + C.make { it.length } + D.each { it.length }
fun getters(): Int = C.value + C.shadowed
fun suppliers(): Any = listOf(C.supplier(), J.factory())
fun extensionPastPrivate(): String = C.hidden
fun smartCast(): Int = if (Holder.name != null) Holder.name.length else 0

object O : J()
fun objectGetter(): Int = O.value

enum class Named { invoke; operator fun invoke(): Int = 1 }
fun entry(): Int = Named.invoke()
class K {
    operator fun invoke(): Int = 1
    companion object { val invoke = K() }
}
fun property(): Int = K.invoke()
