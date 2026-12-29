//! verdict: javac 27.0.1.1 reject h=d3e549a692903f22 compiler.err.ref.ambiguous@28:10
// `D` declares `<T extends Object & CharSequence> m(T)` and the abstract
// `<T extends CharSequence> m(T)`. Each is as specific as the other for a
// `String`, but their type parameters have different bounds, so the two
// signatures aren't the same (JLS 8.4.4) nor override-equivalent (JLS 8.4.2):
// the concrete one doesn't win over the abstract one, and the call is
// ambiguous (JLS 15.12.2.5). Near miss: `Impl`'s `<U extends CharSequence>
// p(U)` has the bounds of `Q`'s `<T extends CharSequence> p(T)` once `U` is
// renamed `T`, so the concrete method is the choice.
class TypeParameterBoundsDiffer {
    abstract static class D {
        public <T extends Object & CharSequence> void m(T t) {}

        public abstract <T extends CharSequence> void m(T t);
    }

    static class Impl {
        public <U extends CharSequence> void p(U u) {}
    }

    interface Q {
        <T extends CharSequence> void p(T t);
    }

    abstract static class R extends Impl implements Q {}

    void use(D d, R r) {
        d.m("x");
//       ^ J11006 type-parameter-bounds-differ
        r.p("x");
    }
}
