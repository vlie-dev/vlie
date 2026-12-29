//! tests: K46001 library-extension-field
// ===== file: r/Rule.java =====
package r;

public class Rule {
    public String message = "";

    public void apply(Object target, Object context) {
    }
}

// ===== file: k/Use.kt =====
package k

import r.Rule

fun configured(): Int = Rule().apply { message = "x" }.message.length
                     // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K46001
