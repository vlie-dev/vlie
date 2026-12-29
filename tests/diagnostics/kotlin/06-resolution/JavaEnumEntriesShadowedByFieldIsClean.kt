//! tests: K06004 java-enum-entries-shadowed
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f3d5c38d796c0890
// ===== file: Shadowed.java =====
public enum Shadowed {
    A;
    public static final int entries = 42;
}
// ===== file: Use.kt =====
fun readField(): Int = Shadowed.entries
