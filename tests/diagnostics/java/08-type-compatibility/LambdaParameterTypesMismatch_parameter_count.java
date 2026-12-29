//! tests: J08026 parameter-count
//! tests: J08026 declared-type
//! verdict: javac 25.0.5 reject h=597ccbc24f63bd60 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@7:22 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@10:31 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@13:31
import java.util.function.Consumer;

class Targets {
    Runnable extra = x -> { };
//~^ J08026 parameter-count

    Consumer<Integer> twice = (x, y) -> { };
//~^ J08026 parameter-count

    Consumer<Integer> other = (String s) -> { };
//~^ J08026 declared-type
}
