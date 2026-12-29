//! tests: K06008 bare-member-call-beats-extension-and-java-getter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3e8e73904c0e683b EXTENSION_SHADOWED_BY_MEMBER@23:9 EXTENSION_SHADOWED_BY_MEMBER@27:13
// ===== file: p/JavaBox.java =====
package p;

import kotlin.jvm.functions.Function0;

public class JavaBox {
    public int foo() { return 1; }
    public Function0<String> getFoo() { return null; }
}
// ===== file: q/BareCalls.kt =====
package q

import p.JavaBox

open class Sub {
    fun foo(): Int = 1
    fun callFromClass(): Int = foo()
}

fun Sub.foo(): String = ""

fun Sub.callFromExtension(): Int = foo()

fun JavaBox.foo(): String = ""

fun JavaBox.callJavaMemberFromExtension(): Int = foo()

class JavaSub : JavaBox() {
    fun callJavaMemberFromClass(): Int = foo()
}
