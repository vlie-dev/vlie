//! tests: K12002 java-overrides-kotlin-generic-nullability
// ===== file: k/Contract.kt =====
package k
interface Contract<T> {
    fun get(): T
    fun put(value: T)
}
// ===== file: j/Box.java =====
package j;
public class Box<T> implements k.Contract<T> {
    public T get() { return null; }
    public void put(T value) {}
}
// ===== file: Use.kt =====
import j.Box

fun read(box: Box<String>, nullable: Box<String?>) {
    val value: String = box.get()
    val maybe: String? = nullable.get()
}

class Strict : Box<String>() {
    init { put(null) } //~ K12002
}

class Nullable : Box<String?>() {
    init { put(null) }
}
