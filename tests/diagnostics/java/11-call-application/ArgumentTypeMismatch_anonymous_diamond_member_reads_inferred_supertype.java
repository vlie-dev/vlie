//! tests: J11003 anonymous-diamond-member-reads-inferred-supertype
//! verdict: javac 27.0.1.1 reject h=6b5a3f526412f636 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:23
// The diamond infers `Box<CharSequence>`, so inside the anonymous class `T`
// is `CharSequence`: `put("x")` infers `U` as `String`, and `plain(1)` passes
// an `int` where a `CharSequence` is expected.
class Box<T extends CharSequence> {
    <U extends T> void put(U u) {}
    void plain(T t) {}
}

class Use {
    void f() {
        new Box<>() {
            private void g() {
                put("x");
                plain(1);
//                    ^ J11003 anonymous-diamond-member-reads-inferred-supertype
            }
        };
    }
}
