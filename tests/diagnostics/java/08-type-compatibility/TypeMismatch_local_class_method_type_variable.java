//! tests: J08001 local-class-method-type-variable
//! verdict: javac 27.0.1.1 reject h=4c8dd1e0d9dec9ba compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:30 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@30:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@33:20
class Out<T> {
    class In {
        T t;
    }

    T get() {
        return null;
    }
}

class Uses {
    <B> void k() {
        class Loc extends Out<B> {
            void q() {
                In x = new In();
                var a = x.t;
                B fine = a;
                String bad = a;
//                           ^ J08001 local-class-method-type-variable
            }
        }
        Loc.In j = new Loc().new In();
        var b = j.t;
        B fine = b;
        String bad = b;
//                   ^ J08001 local-class-method-type-variable
        Out<B> ok = new Loc();
        Out<String> o = new Loc();
//                      ^ J08001 local-class-method-type-variable
        var c = new Loc().get();
        String s = c;
//                 ^ J08001 local-class-method-type-variable
    }
}
