//! tests: J06005 callback-input-resolved-before-the-callbacks
//! verdict: javac 27.0.1.1 reject h=84c422e5e6a25765 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@16:35 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@17:21
import java.util.function.Function;
import java.util.function.Supplier;

class Probe {
    static <T, U> U cycle(Function<T, U> first, Function<U, T> second) {
        return null;
    }

    static <T> void alone(Function<T, Integer> function) {}

    static <T> void decided(Function<T, Integer> function, Supplier<T> supplier) {}

    void use() {
        String text = cycle(t -> t.trim(), x -> x); //~ J06005 callback-input-resolved-before-the-callbacks
        alone(t -> t.length()); //~ J06005 callback-input-resolved-before-the-callbacks
        decided(t -> t.intValue(), () -> 1);
    }
}
