//! tests: J08045 ambiguous-static-and-instance-search
//! verdict: javac 27.0.1.1 reject h=9f72f5f4b27bc65f compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@13:43 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@15:39
import java.util.function.Function;

class AmbiguousSearches {
    static class Both {
        static String name(Both b) { return ""; }

        String name() { return ""; }
    }

    void use() {
        Function<Integer, String> boxed = Integer::toString;
//~^ J08045 ambiguous-static-and-instance-search
        Function<Both, String> both = Both::name;
//~^ J08045 ambiguous-static-and-instance-search
    }
}
