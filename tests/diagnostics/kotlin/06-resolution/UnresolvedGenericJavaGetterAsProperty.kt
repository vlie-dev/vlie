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
