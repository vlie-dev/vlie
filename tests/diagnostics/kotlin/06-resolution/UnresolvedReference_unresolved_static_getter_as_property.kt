//! verdict: kotlinc 2.4.20 reject h=2d2e87284ae63adb UNRESOLVED_REFERENCE@11:24
//! tests: K06004 unresolved-static-getter-as-property
// ===== file: J.java =====
package a;
public class J {
    public static String getStat() { return ""; }
}
// ===== file: main.kt =====
package a
// A static getter gives the class no property: only an instance getter does.
fun read(): String = J.stat
                  // ^^^^^^ K06004
