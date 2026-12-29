//! verdict: kotlinc 2.4.20 accept h=4d83ad13ba8ac88f
//! tests: K06004 kotlin-override-of-java-getter-as-property
//! expect: none
// ===== file: j/JBase.java =====
package j;
public class JBase {
    public String getName() { return "j"; }
}
// ===== file: k/K.kt =====
package k

import j.JBase

// A Kotlin override of a Java getter keeps the getter's property.
class K : JBase() {
    override fun getName(): String = "k"
}

fun f(k: K): String = k.name
