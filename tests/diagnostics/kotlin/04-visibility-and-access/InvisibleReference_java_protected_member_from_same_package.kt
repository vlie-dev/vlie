//! tests: K04002 java-protected-member-from-same-package
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=16f0d2f6aa10b769
// ===== file: p/Bean.java =====
package p;

public class Bean {
    protected int kept;
    protected int size() { return kept; }
}
// ===== file: p/Use.kt =====
package p

// Java's protected includes the package.
fun use(b: Bean): Int {
    b.kept = 1
    return b.kept + b.size()
}
