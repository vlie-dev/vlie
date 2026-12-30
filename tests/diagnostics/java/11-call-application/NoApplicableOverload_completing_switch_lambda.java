//! verdict: javac 27.0.1.1 reject h=1a5236e3457078e7 compiler.err.cant.apply.symbols(-,kindname.method)@10:9 compiler.err.cant.apply.symbols(-,kindname.method)@15:9
import java.util.function.Function;
import java.util.function.Supplier;

class Use {
    void get(Supplier<Integer> task) {}
    void get(Function<Integer, Integer> task) {}

    void run(int i) {
        get(() -> { //~ J11002 completing-switch-lambda
            switch (i) {
                case 0: throw new IllegalStateException();
            }
        });
        get(() -> { //~ J11002 completing-switch-lambda
            switch (i) {
                case 0: if (i == 0) break;
                default: throw new IllegalArgumentException();
            }
        });
    }
}
