//! tests: J11003 raw-local-or-anonymous-subclass-parameter
//! verdict: javac 27.0.1.1 reject h=cb5d9789d9a954b9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@18:23 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@25:21
// A local or an anonymous class extending a raw type inherits its members
// erased (JLS 4.8), so an unqualified call checks its argument against the
// erasure of the parameter, `CharSequence`, which an `int` doesn't convert to.
class Box<T extends CharSequence> {
    <U extends T> void put(U u) {}

    void plain(T t) {}
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f() {
        class Local extends Box {
            void g() {
                plain("x");
                plain(1);
                //    ^ J11003 raw-local-or-anonymous-subclass-parameter
            }
        }
        new Box() {
            void g() {
                plain("x");
                put(1);
                //  ^ J11003 raw-local-or-anonymous-subclass-parameter
            }
        };
    }
}
