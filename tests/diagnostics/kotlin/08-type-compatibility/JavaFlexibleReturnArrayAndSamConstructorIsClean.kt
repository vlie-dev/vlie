//! verdict: kotlinc 2.4.20 accept h=012a94e4522f43b9
// ===== file: JavaApi.java =====
import java.util.Map;
import java.util.function.Function;
import java.util.function.Supplier;

public class JavaApi {
    public String getRemoteAddr() { return ""; }
    public static Map<String, String> getEnv() { return null; }
    public static void assertArrayEquals(Object[] expected, Object[] actual) {}
    public void visit(String[] interfaces) {}
}
// ===== file: Use.kt =====
import java.util.function.Function
import java.util.function.Supplier

class Ctx(val api: JavaApi)

class Config(
    val env: () -> Map<String, String> = { JavaApi.getEnv() },
    val addr: (Ctx) -> String = { it.api.remoteAddr },
)

fun checkArrays(items: List<String>, raw: Array<out String>?) {
    JavaApi.assertArrayEquals(arrayOf("a", "b"), items.toTypedArray())
    object : JavaApi() {
        override fun visit(interfaces: Array<out String>?) {
            super.visit(interfaces)
        }
    }.visit(raw)
}

fun checkSamConstructors(): Int {
    val s = Supplier { JavaApi() }
    val len = s.get().remoteAddr.length //~ K46001
    //~^ K46001
    val f = Function { port: Int? -> port.toString() }
    return len + f.apply(443).length //~ K46001
}
