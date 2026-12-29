//! tests: J11003 reference-through-an-unresolved-bound
//! tests: J08010 reference-through-an-unresolved-bound
//! verdict: javac 27.0.1.1 reject h=9a4fef8a3685af70 compiler.err.cant.resolve(-,kindname.class)@24:19
// `Missing` names no type, so whether `T` reaches `Known` is unknown, and
// javac reports only the name, never the references: the second search of
// `Known::nm` isn't ruled out (JLS 15.13.1).
import java.util.List;
import java.util.function.Function;

interface H<T> {
    void take(Function<T, String> f);
}

class Known {
    String nm() {
        return "";
    }

    String nm(int width) {
        return "";
    }
}

class V<T extends Missing> {
    //~^ J06007
    List<String> names(List<T> items) {
        return items.stream().map(Known::nm).toList();
    }

    void take(H<T> h) {
        h.take(Known::nm);
    }
}
