//! tests: K06008 explicit-java-generic-callback
//! at: K46001@17:5 K46001@17:5
//! verdict: kotlinc 2.4.20 accept h=11fec9e453d27045
//! language-version: 2.0
// ===== file: Runner.java =====
import java.util.function.Function;
import java.util.function.UnaryOperator;

public class Runner {
    public static Object run(Function<Object, Object> block) { return null; }
    public static <T> T run(UnaryOperator<T> block) { return null; }
}
// ===== file: Use.kt =====
import java.util.concurrent.Executors

fun nestedMap(): Map<String, String> =
    Executors.newSingleThreadExecutor().submit<Map<String, String>?> { emptyMap() }.get().orEmpty()

fun typedCallback(): List<String> =
    Runner.run<List<String>?> { it?.toList() }.orEmpty()
