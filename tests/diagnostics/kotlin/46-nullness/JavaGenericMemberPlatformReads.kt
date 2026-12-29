// ===== file: j/Holder.java =====
package j;
public class Holder<T> {
    public T field;
    public T get() { return field; }
}
// ===== file: Use.kt =====
import j.Holder

fun read(holder: Holder<String>, nullable: Holder<String?>) {
    val a: String = holder.get() //~ K46001 generic-member-initializer
    val b: String = holder.field //~ K46001 generic-member-initializer
    val c = nullable.get()
    c.length //~ K12004
}
