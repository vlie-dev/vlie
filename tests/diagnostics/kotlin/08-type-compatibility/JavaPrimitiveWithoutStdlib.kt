//! workspace-classpath: no-stdlib
//! compilation: J33062
// ===== file: Values.java =====
public class Values {
    public static int count() { return 1; }
    public static boolean ready() { return true; }
}
// ===== file: Read.kt =====
fun count(): Int = Values.count()
fun ready(): Boolean = Values.ready()
