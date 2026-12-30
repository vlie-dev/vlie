//! tests: J08010 checked-against-the-selected-parameter
//! verdict: javac 27.0.1.1 reject h=ee4146f7f215b8ac compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@15:15
import java.util.function.Consumer;

class Probe {
    static void over(String text) {}

    static void over(Thread thread) {}

    static void plain(Consumer<Integer> action) {}

    static void words(Consumer<String> action) {}

    void use() {
        plain(Probe::over); //~ J08010 checked-against-the-selected-parameter
        words(Probe::over);
    }
}
