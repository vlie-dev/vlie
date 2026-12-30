//! tests: K11003 java-generic-member-platform-arguments
//! verdict: kotlinc 2.5.0 accept h=f4dbcdd792acd5e9
//! expect: none
// ===== file: j/Holder.java =====
package j;
public class Holder<T> {
    public interface Sink<U> {}
    public void put(T value) {}
    public void subscribe(Sink<T> sink) {}
    public T field;
}
// ===== file: Use.kt =====
import j.Holder

fun use(holder: Holder<String>, nullable: Holder<String?>, sink: Holder.Sink<String?>) {
    holder.subscribe(sink)
    holder.put(null)
    holder.put("value")
    nullable.put(null)
    holder.field = null
}

class Inherited : Holder<String>() {
    fun connect(sink: Holder.Sink<String?>) {
        subscribe(sink)
        put(null)
    }
}
