//! verdict: javac 27.0.1.1 reject h=957382b0203cf8ce compiler.err.ref.ambiguous@32:20
// `twice` is overloaded, so `Inexact::twice` is an inexact method reference,
// not pertinent to applicability: both overloads apply, and with neither
// `Function` nor `Supplier` a subtype of the other the call is ambiguous
// (JLS 15.13.1, 15.12.2.5). The exact `once` reference picks by its function
// type.
import java.util.function.Function;
import java.util.function.Supplier;

class Inexact {
    static String p(Function<String, String> function) {
        return "";
    }

    static int p(Supplier<String> supplier) {
        return 0;
    }

    static String twice(String s) {
        return s;
    }

    static String twice() {
        return "";
    }

    static String once() {
        return "";
    }

    void use() {
        String r = p(Inexact::twice);
//                 ^ J11006 inexact-method-reference-compared-by-subtyping
        int s = p(Inexact::once);
    }
}
