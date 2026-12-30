//! verdict: javac 27.0.1.1 reject h=fe304bf93b24ccc1 compiler.err.ref.ambiguous@20:9
// `s -> s.length()` has a statement expression for its body, so it is both
// void- and value-compatible and potentially compatible with `Function` and
// `Consumer` alike (JLS 15.12.2.1); being implicitly typed it is compared by
// subtyping, and the call is ambiguous. `s -> 1` is value-compatible only, so
// only the `Function` overload applies.
import java.util.function.Consumer;
import java.util.function.Function;

class LambdaBothVoidAndValueCompatible {
    static String n(Function<String, Integer> function) {
        return "";
    }

    static int n(Consumer<String> consumer) {
        return 0;
    }

    void use() {
        n(s -> s.length());
//      ^ J11006 lambda-both-void-and-value-compatible
        String picked = n(s -> 1);
    }
}
