//! verdict: javac 27.0.1.1 reject h=75614ba6b177fbcc compiler.err.ref.ambiguous@24:9 compiler.err.ref.ambiguous@26:9 compiler.err.ref.ambiguous@28:9
// An implicitly typed lambda isn't pertinent to applicability, so both
// overloads apply, and JLS 15.12.2.5 compares their parameters for it by
// subtyping alone: neither `Function` nor `ToIntFunction` is a subtype of the
// other, whatever their type arguments, so each call is ambiguous. The
// explicitly typed lambda is compared by its function type and picks one.
import java.util.function.Function;
import java.util.function.ToIntFunction;

class ImplicitLambdaComparedBySubtyping {
    static void same(Function<String, Integer> function) {}

    static void same(ToIntFunction<String> function) {}

    static String differ(Function<String, Integer> function) {
        return "";
    }

    static int differ(ToIntFunction<Integer> function) {
        return 0;
    }

    void use() {
        same(s -> 1);
//      ^ J11006 implicit-lambda-compared-by-subtyping
        differ(s -> 1);
//      ^ J11006 implicit-lambda-compared-by-subtyping
        differ(s -> s.length());
//      ^ J11006 implicit-lambda-compared-by-subtyping
        same((String s) -> 1);
        String picked = differ((String s) -> 1);
    }
}
