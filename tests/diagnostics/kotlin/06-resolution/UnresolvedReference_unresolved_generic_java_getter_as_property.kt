//! verdict: kotlinc 2.4.20 reject h=1e9c85f79839dbbf UNRESOLVED_REFERENCE@14:30
//! tests: K06004 unresolved-generic-java-getter-as-property
// ===== file: j/JBase.java =====
package j;
public class JBase {
    public <T> T getGeneric() { return null; }
}
// ===== file: k/K.kt =====
package k

import j.JBase

// A generic method is no getter, so `getGeneric()` gives no property.
fun g(b: JBase): String? = b.generic
                        // ^^^^^^^^^ K06004
