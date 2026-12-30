//! verdict: javac 27.0.1.1 reject h=9124b2fb21cf86e8 compiler.err.cant.apply.symbols(-,kindname.method)@15:9 compiler.err.lambda.body.neither.value.nor.void.compatible@15:27 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@24:9 compiler.err.lambda.body.neither.value.nor.void.compatible@24:24
import java.util.function.Consumer;
import java.util.function.Function;

class Neither {
    interface Named {
        String name(String x);
    }

    static void overloaded(Named named) {}
    static void overloaded(Consumer<String> consumer) {}
    static <T> void generic(Function<String, T> function) {}

    void m() {
        overloaded((x) -> {
            //~^ J10007 overloaded-call
            //~^^ J11002 neither-compatible-lambda-argument
            if (x == null) {
                return;
            } else {
                return x;
            }
        });
        generic((x) -> {
            //~^ J10007 generic-function-type
            //~^^ J11003 generic-candidate-neither-compatible-lambda
            if (x == null) {
                return;
            } else {
                return x;
            }
        });
    }
}
