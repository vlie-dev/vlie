//! verdict: kotlinc 2.4.20 accept h=e878b69fc0d098b4
//! expect: none
//! tests: K10004 platform-generic-fallback
// ===== file: sibling/Api.java =====
package sibling;
public class Api {
    public static class Key<T> {}
    public <T> T pick(Key<T> key, T value) { return value; }
    public String pick(String name, String value) { return value; }
}
// ===== file: sibling/Use.kt =====
package sibling
fun typedNullable(api: Api, key: Api.Key<String>, fallback: String?): String =
    api.pick(key, fallback) ?: "default"
fun nullableKey(api: Api, key: Api.Key<String?>): String? = api.pick(key, null)
