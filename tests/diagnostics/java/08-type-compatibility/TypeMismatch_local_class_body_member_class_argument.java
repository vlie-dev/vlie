//! verdict: javac 27.0.1.1 reject h=12bb7fe2d8072cd2 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@25:29
class Out<T> {
    class In {
        T t;
    }
}

class Uses {
    void local() {
        class Loc extends Out<String> {
            void q() {
                In x = new In();
                var s = x.t;
                Integer n = s;
//                          ^ J08001 local-class-body-member-class-argument
            }
        }
    }

    void anonymous() {
        Out<String> o = new Out<String>() {
            void r() {
                In y = new In();
                var s = y.t;
                Integer n = s;
//                          ^ J08001 local-class-body-member-class-argument
            }
        };
    }
}
