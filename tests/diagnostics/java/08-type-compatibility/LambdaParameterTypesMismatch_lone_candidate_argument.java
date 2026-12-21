//! tests: J08026 lone-candidate-argument
//! verdict: javac 25.0.5 reject h=ecb489752b2fb752 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@30:13 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@32:13 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@34:14 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@36:16 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@38:19 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@40:14 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@46:10
import java.util.function.BiFunction;
import java.util.function.Function;
import java.util.function.Supplier;

class Tasks {
    Tasks(Runnable task) {
    }

    static void run(Runnable task) {
    }

    static void map(Function<String, String> f) {
    }

    static void join(BiFunction<String, String, String> f) {
    }

    static <T> void supply(Supplier<T> s) {
    }

    static void pick(Runnable task) {
    }

    static void pick(Runnable task, int times) {
    }

    void use() {
        run(x -> x);
//          ^ J08026 lone-candidate-argument
        map(() -> "s");
//          ^ J08026 lone-candidate-argument
        join(a -> a);
//           ^ J08026 lone-candidate-argument
        supply(x -> x);
//             ^ J08026 lone-candidate-argument
        new Tasks((a, b) -> {});
//                ^ J08026 lone-candidate-argument
        pick(x -> {});
//           ^ J08026 lone-candidate-argument
    }
}

enum Mode {
    FAST(x -> x);
//       ^ J08026 lone-candidate-argument

    Mode(Runnable task) {
    }
}
