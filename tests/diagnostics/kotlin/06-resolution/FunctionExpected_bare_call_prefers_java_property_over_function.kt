//! tests: K06007 bare-call-prefers-java-property-over-function
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5dd2f9451a35e546
// ===== file: p/Hooks.java =====
package p;

public class Hooks {
    public interface Extended { int run(); }
    public interface Own { String invoke(int a); }
    public Extended getExtended() { return null; }
    public Own getOwn() { return null; }
    public Own isReady() { return null; }
    public kotlin.jvm.functions.Function1<Integer, String> getFunction() { return null; }
}
// ===== file: q/Use.kt =====
package q

import p.Hooks

operator fun Hooks.Extended.invoke(a: Int): String = ""

fun extended(a: Int): Int = a

fun own(a: Int): Int = a

fun own(a: String): Int = 1

fun isReady(a: Int): Int = a

fun function(a: Int): Int = a

// A value that invokes itself comes before a function declared further out,
// and one that needs an extension comes after it.
class Sub : Hooks() {
    fun f() {
        val value: String? = own(1)
        val ready: String? = isReady(1)
        val called: String? = function(1)
        val outer: Int = extended(1)
        val taken: Int = own("")
        println("$value$ready$called$outer$taken")
    }
}

fun Hooks.around(): String? = own(1)
