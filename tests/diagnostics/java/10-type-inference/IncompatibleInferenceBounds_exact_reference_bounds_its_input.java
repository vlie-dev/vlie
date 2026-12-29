//! tests: J10002 exact-reference-bounds-its-input
//! verdict: javac 27.0.1.1 reject h=dd7291c2aed845bc compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@11:9
import java.util.function.Consumer;

class Probe {
    static void one(String text) {}

    static <T> void each(Consumer<T> action, T value) {}

    void use() {
        each(Probe::one, 1); //~ J10002 exact-reference-bounds-its-input
        each(Probe::one, "text");
    }
}
