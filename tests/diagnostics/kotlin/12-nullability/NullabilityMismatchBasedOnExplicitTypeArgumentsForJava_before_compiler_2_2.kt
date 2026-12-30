//! language-version: 2.1
//! kotlin-compiler: 2.1.21
//! tests: K46001 platform-type
//! verdict: kotlinc 2.1.21 accept h=6145c88918bac823
// ===== file: a/Box.java =====
package a;

public class Box {
    public static <T> T id(T value) { return value; }
}

// ===== file: usage.kt =====
import a.Box

fun take(value: String) {}

fun initializer() {
    val value: String = Box.id<String?>(null) //~ K46001 platform-type
}
fun argument() = take(Box.id<String?>(null))
fun receiver(): Int = Box.id<String?>(null).length //~ K46001 platform-type
fun result(): String = Box.id<String?>(null) //~ K46001 platform-type
