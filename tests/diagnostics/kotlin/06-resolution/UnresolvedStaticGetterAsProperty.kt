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
