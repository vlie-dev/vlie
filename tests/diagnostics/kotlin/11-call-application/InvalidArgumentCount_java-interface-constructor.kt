//! verdict: kotlinc 2.4.20 reject h=a5262aedf95a1b08 INTERFACE_AS_FUNCTION@12:13
//! tests: K11002 java-interface-constructor
// ===== file: J.java =====
public class J {
    public interface One { void on(String s); }
    public interface Two { void a(); void b(); }
}
// ===== file: Use.kt =====
import J.One
val qualified: J.One = J.One { println(it.length) } //~ K46001
val imported: One = One { println(it.length) } //~ K46001
val two = J.Two { } //~ K14035
