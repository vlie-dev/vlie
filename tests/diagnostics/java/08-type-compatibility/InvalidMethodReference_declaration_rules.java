//! tests: J08010 inapplicable-parameter-types
//! tests: J08010 static-method-in-bound-lookup
//! tests: J08046 static-method-in-bound-lookup
//! tests: J08010 inaccessible-method
//! tests: J08047 inaccessible-method
//! tests: J08010 array-constructor-arity
//! verdict: javac 25.0.5 reject h=345864c42a6f9952 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@22:20 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@24:24 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@26:26 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@28:25 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@30:26
class References {
    interface Sink {
        void take(Integer value);
    }

    static void take(String s) { }

    static void none() { }

    static void none(String s) { }

    static void shared() { }

    void check(Object o) {
        Sink one = References::take;
//~^ J08010 inapplicable-parameter-types
        Sink several = References::none;
//~^ J08010 inapplicable-parameter-types
        Runnable bound = new References()::shared;
//~^ J08046 static-method-in-bound-lookup
        Runnable copy = o::clone;
//~^ J08047 inaccessible-method
        Runnable array = String[]::new;
//~^ J08010 array-constructor-arity
    }
}
