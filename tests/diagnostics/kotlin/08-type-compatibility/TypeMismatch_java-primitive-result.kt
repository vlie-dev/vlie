//! tests: K08001 java-primitive-result
//! workspace-classpath: no-stdlib
//! compilation: J33062
// No standalone verdict: the workspace omits the Kotlin standard library.
// ===== file: Values.java =====
public class Values {
    public static int count() { return 1; }
    public static boolean ready() { return true; }
}
// ===== file: Read.kt =====
fun read() {
    val count: Int = Values.count()
    val ready: Boolean = Values.ready()
    val number: Number = Values.count()
    val wrong: Boolean = Values.count() //~ K08001
}
