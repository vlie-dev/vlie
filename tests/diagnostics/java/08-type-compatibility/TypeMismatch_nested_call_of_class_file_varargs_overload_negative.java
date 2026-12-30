//! tests: J08001 nested-call-of-class-file-varargs-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8815d09892785265
// A class file's variable-arity method is a candidate for any argument
// count from its fixed arity up (JLS 15.12.2.1), so where it and a
// fixed-arity overload disagree on a parameter, a generic call there gets
// no target before selection, and joins the selected method's inference
// (reactor's `Flux.concat(mono, Flux.error(e))` beside
// `concat(Publisher, int)`).
import java.util.Collections;
import java.util.List;
import java.util.Set;

class VarargsOverloads {
    static <T> T pick() { return null; }

    static <T> List<T> none() { return null; }

    void m() {
        List<String> strings = List.of("a", pick());
        Set<List<Object>> lists = Set.of(none(), Collections.emptyList());
        String joined = String.join(",", none());
        List<Integer> integers = List.of(1, 2, pick());
    }
}
