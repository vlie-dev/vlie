//! tests: J08020 kotlin-interface-without-fun
//! expect: none
// ===== file: k/Plain.kt =====
package k

interface Plain {
    fun length(value: String): Int
}

fun measure(plain: Plain): Int = plain.length("x")

interface PBase {
    fun length(value: String): Int
}
interface PlainInh : PBase

interface PGen<T> {
    fun length(value: T): Int
}
interface PlainGen : PGen<String>
// ===== file: j/User.java =====
package j;

import k.Plain;
import k.PlainKt;
import k.PlainGen;
import k.PlainInh;

// A Java lambda implements any interface with one abstract method (JLS 9.8),
// a Kotlin one declared without `fun` included.
class User {
    int f() {
        Plain plain = value -> value.length();
        PlainInh inherited = value -> value.length();
        PlainGen generic = value -> value.length();
        return plain.length("y") + PlainKt.measure(String::length)
                + inherited.length("a") + generic.length("b");
    }
}
