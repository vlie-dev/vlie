//! tests: K10004 java-generic-target-fallback-mismatch
//! verdict: kotlinc 2.4.20 reject h=9e3888e171f0cb43 INITIALIZER_TYPE_MISMATCH@21:19 INITIALIZER_TYPE_MISMATCH@22:19 INITIALIZER_TYPE_MISMATCH@23:25 INITIALIZER_TYPE_MISMATCH@24:16 UNSAFE_CALL@25:23
//! tests: K12004 completed-generic-call
// ===== file: review/Api.java =====
package review;
import java.util.List;
public class Api {
    public static class Key<T> {}
    public <T> T value(Key<T> key, T fallback) { return fallback; }
    public static <T> T orElse(T first, T second) { return first == null ? second : first; }
    public <T> void same(Key<T> first, Key<T> second, T fallback) {}
    public <T> T arr(Key<T> key, T[] values) { return values[0]; }
    public static <T> T id(T value) { return value; }
    public static <T> List<T> one(T value) { return java.util.Collections.singletonList(value); }
}
// ===== file: review/Use.kt =====
package review
import java.util.Objects
fun <T> kid(x: T): T = x
fun rejected(v: String?, intOrNull: Int?) {
    val a: String = Objects.requireNonNull(v) //~ K12001
    val b: String = kid(Api.id(v)) //~ K12001
    val c: List<String> = Api.one(v) //~ K08001
    val d: Int = Objects.requireNonNullElse(intOrNull, 0) //~ K12001
    Api.orElse("a", v).length //~ K12004
}
