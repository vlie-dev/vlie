// ===== file: k/Plain.kt =====
package k

interface Plain {
    fun length(value: String): Int
}
// ===== file: j/User.java =====
package j;

import k.Plain;

class User {
    Plain f() {
        Plain plain = value -> value.length();
        return plain;
    }
}
