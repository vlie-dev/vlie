//! verdict: kotlinc 2.4.20 accept h=3aad7b8d1cac24d2
//! tests: K11003 java-override-nullability-merge
//! expect: none
// ===== file: k/Contracts.kt =====
package k
interface Base { fun get(): String? }
interface A : Base
interface B : Base { override fun get(): String }
interface NonNull {
    fun put(value: String)
    fun nested(value: List<String>)
}
interface Nullable {
    fun put(value: String?)
    fun nested(value: List<String?>)
}
// ===== file: j/First.java =====
package j;
public class First implements k.A, k.B, k.NonNull, k.Nullable {
    public String get() { return ""; }
    public void put(String value) {}
    public void nested(java.util.List<String> value) {}
}
// ===== file: j/Second.java =====
package j;
public class Second implements k.B, k.A, k.Nullable, k.NonNull {
    public String get() { return ""; }
    public void put(String value) {}
    public void nested(java.util.List<String> value) {}
}
// ===== file: Use.kt =====
import j.First
import j.Second

class FirstChild : First() {
    fun use(values: List<String?>) {
        val result: String = get()
        super.put(null)
        super.nested(values)
    }
}
class SecondChild : Second() {
    fun use(values: List<String?>) {
        val result: String = get()
        super.put(null)
        super.nested(values)
    }
}
