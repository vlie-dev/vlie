//! tests: J08010 second-search-needs-a-bound-reaching-the-qualifier
//! tests: J11003 second-search-needs-a-bound-reaching-the-qualifier
//! verdict: javac 27.0.1.1 reject h=2b8f34eecf391f3b compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@31:16 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@36:16 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@41:16 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@46:16 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@51:16 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.assignment.exists,-)@56:21
// `Eq::name` is inexact, and both of its methods are instance methods, so
// only the second, unbound search can find one. It runs only when the
// function type's first parameter is a subtype of `Eq` (JLS 15.13.1), which
// a type variable or a capture is only through its bounds (JLS 4.10.2): `S`,
// a capture of `?`, `? extends Number` or `? super Eq`, and a
// `T extends Number` never are, so the reference has no declaration. A
// capture of `? extends Eq` and `Eq` itself reach it.
import java.util.function.Function;

interface H<T> {
    void take(Function<T, String> f);

    <R> R gen(Function<T, R> f);
}

class Eq {
    String name() {
        return "";
    }

    String name(int width) {
        return "";
    }
}

class Searches<S> {
    void plain(H<S> h) {
        h.take(Eq::name);
//~^ J08010 second-search-needs-a-bound-reaching-the-qualifier
    }

    void wildcard(H<?> h) {
        h.take(Eq::name);
//~^ J08010 second-search-needs-a-bound-reaching-the-qualifier
    }

    void upper(H<? extends Number> h) {
        h.take(Eq::name);
//~^ J08010 second-search-needs-a-bound-reaching-the-qualifier
    }

    void lower(H<? super Eq> h) {
        h.take(Eq::name);
//~^ J08010 second-search-needs-a-bound-reaching-the-qualifier
    }

    <T extends Number> void bounded(H<T> h) {
        h.take(Eq::name);
//~^ J08010 second-search-needs-a-bound-reaching-the-qualifier
    }

    String generic(H<S> h) {
        return h.gen(Eq::name);
//~^ J11003 second-search-needs-a-bound-reaching-the-qualifier
    }

    void reaches(H<? extends Eq> h, H<Eq> exact) {
        h.take(Eq::name);
        exact.take(Eq::name);
    }
}
