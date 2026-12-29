//! tests: J09011 unbounded-formal-or-target
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=7642a6f65a415a72
import java.util.List;
import java.util.function.Function;

// Condition: a target or a formal whose argument is `? extends Object`, and
// a method reference whose function type gives the search its arguments.
@SuppressWarnings("rawtypes")
class Wide {
    static void any(List<? extends Object> l) {}

    void run(List raw) {
        List<? extends Object> a = raw;
        any(raw);
        Function<List<String>, Integer> size = List::size;
    }
}
