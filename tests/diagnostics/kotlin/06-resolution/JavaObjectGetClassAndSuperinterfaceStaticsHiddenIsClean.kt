//! verdict: kotlinc 2.4.20 accept h=44adfe3209c2e9fc
// ===== file: JavaHolder.java =====
public class JavaHolder {
    public String tag() { return "ok"; }
}
// ===== file: JavaStaticBase.java =====
public interface JavaStaticBase {
    static <E> JavaStaticBase of(E... elements) { return null; }
}
// ===== file: JavaStaticImpl.java =====
public class JavaStaticImpl implements JavaStaticBase {
    public static <E> JavaStaticImpl of(E a, E b, E c, E d, E e, E f, E... rest) { return null; }
}
// ===== file: Use.kt =====
class Wrapper(val label: String)

private fun JavaHolder.getClass(): Wrapper = Wrapper(tag())

fun use(holder: JavaHolder): String {
    val w = holder.getClass()
    val s = JavaStaticImpl.of("a", "b", "c", "d", "e", "f", "g", "h")
    return w.label + s.toString() //~ K46001
}
