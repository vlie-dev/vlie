// ===== file: J.java =====
public class J {
    public interface One { void on(String s); }
    public interface Two { void a(); void b(); }
}
// ===== file: Use.kt =====
import J.One
val qualified: J.One = J.One { println(it.length) }
val imported: One = One { println(it.length) }
val two = J.Two { } //~ K14035
