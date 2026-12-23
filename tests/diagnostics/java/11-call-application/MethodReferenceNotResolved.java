//! tests: J11012 no-method-of-the-name
//! tests: J11012 private-supertype-method
//! tests: J11012 static-method-through-parameterized-type
//! tests: J11017 static-method-through-parameterized-type
//! tests: J11012 raw-constructor-with-type-arguments
//! tests: J11016 raw-constructor-with-type-arguments
//! verdict: javac 25.0.5 reject h=87729bf3cde4eb39 compiler.err.invalid.mref(compiler.misc.cant.resolve.location.args,kindname.method)@24:24 compiler.err.invalid.mref(compiler.misc.cant.resolve.args,kindname.method)@26:27 compiler.err.invalid.mref(compiler.misc.static.mref.with.targs,kindname.method)@28:44 compiler.err.invalid.mref(compiler.misc.mref.infer.and.explicit.params,kindname.constructor)@30:37
import java.util.function.Supplier;

class References<X> {
    interface Sink {
        void take(Integer value);
    }

    interface Hidden {
        private void secret() { }
    }

    static class Box<T> { }

    static void stop() { }

    void check() {
        Sink missing = References::absent;
//~^ J11012 no-method-of-the-name
        Runnable hidden = ((new Hidden() { }))::secret;
//~^ J11012 private-supertype-method
        Runnable parameterized = References<String>::stop;
//~^ J11017 static-method-through-parameterized-type
        Supplier<Box<String>> raw = Box::<Number>new;
//~^ J11016 raw-constructor-with-type-arguments
    }
}
