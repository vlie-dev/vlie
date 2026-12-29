//! tests: J11003 lambda-arity-raw-diagnostics
//! options: -XDrawDiagnostics
//! verdict: javac 27.0.1.1 reject h=994e403897ce01ff compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.method)@17:9 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@19:9 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@21:9 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@23:9
import java.util.function.Supplier;

class Tasks {
    Tasks(Runnable task) {
    }

    static void run(Runnable task) {
    }

    static <T> void supply(Supplier<T> s) {
    }

    void use() {
        run(x -> x);
//      ^ J11003 lambda-arity-raw-diagnostics
        supply(x -> x);
//      ^ J11003 lambda-arity-raw-diagnostics
        new Tasks(x -> x);
//      ^ J11003 lambda-arity-raw-diagnostics
        new Tasks(x -> x) {
//      ^ J11003 lambda-arity-raw-diagnostics
        };
    }
}
