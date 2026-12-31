//! tests: K10004 java-generic-binary-overload-fallback
//! verdict: kotlinc 2.5.0 accept h=3883e347a853dcb7
//! at: K46001@17:5
//! tests: K11003 platform-generic-fallback
// ===== file: classpath/lib/review/Props.java =====
package review;
public class Props {
    public static class Key<T> {}
    public static class OtherKey<T> {}
    public <T> T getValue(Key<T> key, T fallback, boolean flag) { return fallback; }
    public <T> T getValue(OtherKey<T> key, T fallback, boolean flag) { return fallback; }
}
// ===== file: review/Use.kt =====
package review
class Base<T>(val w: T)
fun <T : Any> use(p: Props, ind: Props.Key<T>, two: Props.OtherKey<T>, b: Base<T>): T =
    p.getValue(ind, null, false) ?: p.getValue(two, b.w, false)
