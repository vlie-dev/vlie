//! verdict: kotlinc 2.4.20 reject h=10d17e3c1bbd7edc INITIALIZER_TYPE_MISMATCH@10:23
// ===== file: evidence/Api.java =====
package evidence;
public class Api {
    public <T> T id(T value) { return value; }
}
// ===== file: evidence/Use.kt =====
package evidence
fun knownNullable(api: Api, fallback: String?) {
    val value: String = api.id(fallback) //~ K12001
}
