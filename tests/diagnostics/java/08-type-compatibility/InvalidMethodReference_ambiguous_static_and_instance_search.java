//! tests: J08010 ambiguous-static-and-instance-search
//! verdict: javac 25.0.5 reject h=27ead96229379318 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@13:43 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@15:39
import java.util.function.Function;

class AmbiguousSearches {
    static class Both {
        static String name(Both b) { return ""; }

        String name() { return ""; }
    }

    void use() {
        Function<Integer, String> boxed = Integer::toString;
//~^ J08010 ambiguous-static-and-instance-search
        Function<Both, String> both = Both::name;
//~^ J08010 ambiguous-static-and-instance-search
    }
}
