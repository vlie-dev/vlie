//! verdict: kotlinc 2.4.20 accept h=89eac9ab44e195f2
//! tests: K11002 implicit-receiver-getter-over-static-field
//! expect: none
//! language-version: 2.0
// ===== file: Counter.java =====
public class Counter {
    public static String count = "static";
    public int getCount() { return 1; }
}
// ===== file: Use.kt =====
fun Counter.readGetterOverStaticField(): Int = count
