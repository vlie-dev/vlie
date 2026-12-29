//! tests: K06007 call-through-java-property
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3013da98fc056c2e
// ===== file: org/jetbrains/annotations/NotNull.java =====
package org.jetbrains.annotations;

public @interface NotNull {}
// ===== file: p/Hooks.java =====
package p;

import org.jetbrains.annotations.NotNull;

public class Hooks {
    public interface Hook { int invoke(String s); }
    private Hook onOpen;
    @NotNull public Hook getOnOpen() { return onOpen; }
    @NotNull public Hook getOnClose() { return onOpen; }
}
// ===== file: q/Use.kt =====
package q

import p.Hooks

operator fun Hooks.Hook.invoke(a: Int, b: Int): Int = a + b

// The value of the property is called, whether or not a private field has its
// name.
fun direct(h: Hooks): Int = h.onOpen(1, 2) + h.onClose(3, 4)

fun implicit(h: Hooks): Int = with(h) { onOpen(1, 2) + onClose(3, 4) }

class Sub : Hooks() {
    fun f(): Int = onOpen(1, 2) + onClose(3, 4)
}
