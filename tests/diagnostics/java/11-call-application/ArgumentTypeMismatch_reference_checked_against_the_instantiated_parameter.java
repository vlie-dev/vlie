//! tests: J11003 reference-checked-against-the-instantiated-parameter
//! verdict: javac 27.0.1.1 reject h=125c521ff1d792e2 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.assignment.exists,-)@13:13
import java.util.function.Consumer;

class Probe {
    static void over(String text) {}

    static void over(Thread thread) {}

    static <T> void each(Consumer<T> action, T value) {}

    void use() {
        each(Probe::over, 1); //~ J11003 reference-checked-against-the-instantiated-parameter
        each(Probe::over, "text");
    }
}
