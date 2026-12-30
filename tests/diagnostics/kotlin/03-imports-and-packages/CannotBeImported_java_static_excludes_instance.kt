//! verdict: kotlinc 2.4.20 reject h=f5d5df206cff7f1b NO_VALUE_FOR_PARAMETER@12:17
//! tests: K03003 java-static-excludes-instance
// ===== file: p/Util.java =====
package p;
public class Util {
    public static int f(int x) { return x; }
    public int f() { return 0; }
}
// ===== file: Use.kt =====
import p.Util.f
fun valid() = f(1)
fun invalid() = f() //~ K11002 instance-overload-not-imported
