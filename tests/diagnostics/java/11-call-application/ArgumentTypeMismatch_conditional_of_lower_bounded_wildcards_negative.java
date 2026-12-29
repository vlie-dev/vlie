//! tests: J11003 conditional-of-lower-bounded-wildcards
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=f74fd0d41d818d96 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
// Two conditional operands of one `Consumer<? super Throwable>` keep its
// lower bound, so the conditional is compatible with a parameter of that
// type, as JDA's
// `ContextException.here(failure == null ? getDefaultFailure() : failure)`
// is, in a default method and in a class beside the interface it implements.
import java.util.function.Consumer;

class Context {
    static Consumer<Throwable> here(Consumer<? super Throwable> acceptor) {
        return null;
    }
}

interface Action<T> {
    static Consumer<? super Throwable> getDefaultFailure() {
        return Impl.getDefaultFailure();
    }

    default void queueAfter(Consumer<? super Throwable> failure, boolean pass) {
        Consumer<? super Throwable> onFailure;
        if (pass) {
            onFailure = Context.here(failure == null ? getDefaultFailure() : failure);
        } else {
            onFailure = failure;
        }
    }
}

class Impl {
    static Consumer<? super Throwable> getDefaultFailure() {
        return null;
    }
}

abstract class Operator<I, O> implements Action<O> {
    protected Consumer<? super Throwable> contextWrap(Consumer<? super Throwable> callback) {
        return Context.here(callback == null ? Action.getDefaultFailure() : callback);
    }
}
