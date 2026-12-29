//! expect: none
//! language-version: 2.0
// ===== file: Counter.java =====
public class Counter {
    public static String count = "static";
    public int getCount() { return 1; }
}
// ===== file: Use.kt =====
fun Counter.readGetterOverStaticField(): Int = count
