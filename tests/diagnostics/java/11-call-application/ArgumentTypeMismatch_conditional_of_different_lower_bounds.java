//! tests: J11003 conditional-of-lower-bounded-wildcards
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=284d241a8adcda47 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.prob.found.req(compiler.misc.incompatible.type.in.conditional,-)@17:46
// A conditional operand whose lower bound doesn't admit the parameter's is
// not compatible with it, so the invocation is an error.
import java.util.function.Consumer;

class Use {
    static void here(Consumer<? super Throwable> callback) {}

    static Consumer<? super Exception> narrowFailure() {
        return null;
    }

    void check(Consumer<? super Throwable> callback) {
        here(callback == null ? narrowFailure() : callback);
//~^ J11003 conditional-of-lower-bounded-wildcards
    }
}
