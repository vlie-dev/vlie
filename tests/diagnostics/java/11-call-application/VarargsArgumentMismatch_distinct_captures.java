//! verdict: javac 27.0.1.1 reject h=0a2846b8299baf65 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.method)@13:13
// A varargs mismatch involving two distinct captures numbers them distinctly
// within the same diagnostic message.
import java.util.List;

class Sink<T> {
    @SuppressWarnings("unchecked")
    void all(T... ts) {}
}

class Use {
    void m(Sink<?> sink, List<?> list) {
        sink.all(list.get(0));
        //~^ J11004
    }
}
