//! tests: K12016 explicit-nullable-type-arg-callback-warn
//! verdict: kotlinc 2.4.21 accept h=050dea9abf9b2b3e NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA@11:44
//! language-version: 2.0
// ===== file: Box.java =====
import java.util.function.Function;

public class Box {
    public static <T> int apply(Function<T, Integer> block) { return 0; }
}
// ===== file: Use.kt =====
fun callback(): Int = Box.apply<String?> { it.length } //~ K12016 explicit-nullable-type-arg-callback-warn
