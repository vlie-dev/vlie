//! tests: K06007 call-through-overridden-java-property
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=09a8400a15362bdf
// ===== file: p/Hooks.java =====
package p;

public class Hooks {
    public interface Hook { int run(); }
    private Hook onOpen;
    public Hook getOnOpen() { return onOpen; }
    public Hook isReady() { return onOpen; }
}
// ===== file: q/Use.kt =====
package q

import p.Hooks

operator fun Hooks.Hook.invoke(a: Int): String = ""

// The override's type is inferred, and the call takes the value it gives. The
// getter `isReady`, which takes no argument, doesn't hide its property.
class Sub : Hooks() {
    override fun getOnOpen() = object : Hooks.Hook { override fun run() = 1 }
    override fun isReady() = getOnOpen()
    fun bare(): String = onOpen(1) + isReady(2)
}

fun through(s: Sub, n: Sub?): String {
    val value: String = s.onOpen(1)
    return value + n?.isReady(2) + s.bare()
}
