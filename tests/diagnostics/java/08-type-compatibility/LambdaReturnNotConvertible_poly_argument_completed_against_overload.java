//! tests: J08009 poly-argument-completed-against-overload
//! verdict: javac 27.0.1.1 reject h=036de565fc86a6d8 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.assignment.exists,-)@16:32
import java.util.List;
import java.util.function.Supplier;
import java.util.stream.Stream;

class Completed {
    void take(Stream<Supplier<String>> s) {}

    void take(String s) {}

    // The generic `map` call has no target while `take` is selected, so its
    // lambda is typed against an unknown result first; once `take` is
    // chosen, `R` is `Supplier<String>` and `() -> 1` returns no String.
    void m(List<String> names) {
        take(names.stream().map(n -> () -> 1));
        //~^ J08009 poly-argument-completed-against-overload
    }
}
