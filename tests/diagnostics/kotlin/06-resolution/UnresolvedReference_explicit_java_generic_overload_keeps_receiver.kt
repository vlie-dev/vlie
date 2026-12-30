//! tests: K06004 explicit-java-generic-overload-keeps-receiver
//! verdict: kotlinc 2.4.21 reject h=cf62a1c146d7b688 UNRESOLVED_REFERENCE@17:12
//! language-version: 2.0
// ===== file: Choice.java =====
public class Choice {
    public static Object pick(String key) { return key; }
    public static <T> T pick(CharSequence key) { return null; }
}
// ===== file: Use.kt =====
fun readList(): List<String> {
    val result = Choice.pick<List<String>?>("key")
    return result.orEmpty()
}

fun unresolved() {
    val result = Choice.pick<List<String>?>("key")
    result.missingExtension() //~ K06004
}
