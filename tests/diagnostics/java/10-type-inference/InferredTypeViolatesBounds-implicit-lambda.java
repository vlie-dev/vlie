//! verdict: javac 27.0.1.1 reject h=671486fb21f364c7 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@8:12
import java.util.function.Function;

class ImplicitLambdaBoundViolation {
    static <A, B extends Number> void map(Function<A, B> f) {}

    static void test() {
        map(x -> "bad");
//~^ J10003 implicit-lambda-bound-mismatch
    }
}
