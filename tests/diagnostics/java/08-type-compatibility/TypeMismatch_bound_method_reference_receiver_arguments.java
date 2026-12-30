//! tests: J08001 bound-method-reference-receiver-arguments
//! verdict: javac 27.0.1.1 reject h=05322e78d68c8244 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@36:17 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@39:17
// A bound method reference's method is a member of its receiver
// expression's type, whose arguments its class's type variables take, so
// `attempt::get` for a `Try<Set<String>>` returns `Set<String>`, and a
// generic method taking it infers that type whether or not a `void`
// overload stands beside it (REQ-5814). junit's
// `assertDoesNotThrow(tryToGetResource::get)` is the shape.
import java.util.Set;

class Attempts {
    interface Executable {
        void execute() throws Throwable;
    }

    interface ThrowingSupplier<R> {
        R get() throws Throwable;
    }

    interface Try<V> {
        V get() throws Exception;
    }

    static void both(Executable executable) {}

    static <R> R both(ThrowingSupplier<R> supplier) {
        return null;
    }

    static <R> R only(ThrowingSupplier<R> supplier) {
        return null;
    }

    void use(Try<Set<String>> attempt) {
        var a = both(attempt::get);
        int i = a;
//~^ J08001 bound-method-reference-receiver-arguments
        var b = only(attempt::get);
        int j = b;
//~^ J08001 bound-method-reference-receiver-arguments
        Set<String> ok = only(attempt::get);
    }
}
