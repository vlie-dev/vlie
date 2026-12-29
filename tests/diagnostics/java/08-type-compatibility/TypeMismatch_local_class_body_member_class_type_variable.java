//! tests: J08001 local-class-body-member-class-argument
//! verdict: javac 27.0.1.1 reject h=5112f7d3f24281b5 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:30 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@29:35
class Out<T> {
    class In {
        T t;
    }
}

class Uses {
    void generic() {
        class Loc<X> extends Out<X> {
            void q() {
                In x = new In();
                var a = x.t;
                X fine = a;
                String bad = a;
//                           ^ J08001 local-class-body-member-class-argument
            }
        }
    }

    void member() {
        class Loc extends Out<String> {
            class Mem {
                void r() {
                    In x = new In();
                    var a = x.t;
                    String fine = a;
                    Integer bad = a;
//                                ^ J08001 local-class-body-member-class-argument
                }
            }
        }
    }
}
