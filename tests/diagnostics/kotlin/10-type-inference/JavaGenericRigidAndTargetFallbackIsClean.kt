//! verdict: kotlinc 2.4.20 accept h=2b5fc6b3c22f14ba
//! tests: K10004 platform-generic-fallback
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
import java.util.Arrays
import java.util.Objects

fun <T : Any> bounded(api: Api, key: Api.Key<T>, d: T): T =
    api.value(key, null) ?: d
fun <T> unbounded(api: Api, key: Api.Key<T>, d: T): T =
    api.value(key, null) ?: d
fun <T : Any> nullable(api: Api, key: Api.Key<T>, v: T?): T? = api.value(key, v)
fun <T> unmarked(api: Api, key: Api.Key<T & Any>, v: T): T = api.value(key, v)
fun <T> marked(api: Api, key: Api.Key<T & Any>, v: T?): T? = api.value(key, v)

fun target(v: String?) {
    val a: String = Api.orElse("a", null) //~ K46001
    val b: String = Api.orElse(v, "a") //~ K46001
    val c: String = Objects.requireNonNullElse(v, "x") //~ K46001
    val d: String = Objects.requireNonNullElseGet(v) { "x" } //~ K46001
    val e: List<String> = Arrays.asList("a", v) //~ K46001
}
fun invariant(api: Api, key: Api.Key<String>, nullable: Api.Key<String?>, values: Array<String?>) {
    api.same(key, nullable, null)
    api.arr(key, values)
}
