//! expect: none
// ===== file: k/Plain.kt =====
package k

interface Plain {
    fun length(value: String): Int
}

fun measure(plain: Plain): Int = plain.length("x")
// ===== file: j/User.java =====
package j;

import k.Plain;
import k.PlainKt;

// A Java lambda implements any interface with one abstract method (JLS 9.8),
// a Kotlin one declared without `fun` included.
class User {
    int f() {
        Plain plain = value -> value.length();
        return plain.length("y") + PlainKt.measure(String::length);
    }
}
