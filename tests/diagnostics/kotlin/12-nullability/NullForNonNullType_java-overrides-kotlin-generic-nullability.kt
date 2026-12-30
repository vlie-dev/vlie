//! verdict: kotlinc 2.4.20 reject h=cf097cc6146ba1c0 NULL_FOR_NONNULL_TYPE@32:19 NULL_FOR_NONNULL_TYPE@38:19 NULL_FOR_NONNULL_TYPE@39:25 NULL_FOR_NONNULL_TYPE@46:19 NULL_FOR_NONNULL_TYPE@55:16
//! tests: K12002 java-overrides-kotlin-generic-nullability
//! tests: K12002 java-override-plain-type-variable
//! varies: a Java override of a plain Kotlin type variable
// ===== file: k/Contract.kt =====
package k
interface Contract<T> {
    fun get(): T
    fun put(value: T)
    fun putStrict(value: T & Any)
}
interface Bounded<T : Any> { fun put(value: T) }
// ===== file: j/Box.java =====
package j;
public class Box<T> implements k.Contract<T> {
    public T get() { return null; }
    public void put(T value) {}
    public void putStrict(T value) {}
}
// ===== file: j/BoundedBox.java =====
package j;
public class BoundedBox<T> implements k.Bounded<T> {
    public void put(T value) {}
}
// ===== file: Use.kt =====
import j.Box
import j.BoundedBox

fun read(box: Box<String>, nullable: Box<String?>) {
    val value: String = box.get() //~ K46001 generic-member-initializer
    val maybe: String? = nullable.get()
    box.putStrict(null) //~ K12002
}

class Strict : Box<String>() {
    init {
        put(null)
        putStrict(null) //~ K12002
        super.putStrict(null) //~ K12002
    }
}

class Nullable : Box<String?>() {
    init {
        put(null)
        putStrict(null) //~ K12002
    }
}

class Bounded : BoundedBox<String>() {
    init { put(null) }
}

class Mapped : java.util.ArrayList<String>() {
    init { add(null) } //~ K12002
}
