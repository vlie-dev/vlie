//! verdict: javac 27.0.1.1 reject h=ff5d24a919403104 compiler.err.cant.resolve.args(-,kindname.method)@20:25 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@27:25
// Local and anonymous classes nested inside a qualified Java anonymous
// creation inherit members through supertypes inherited from the qualified
// parent.
class Outer {
    class Inner {
        class Deep {
            void m() {}
        }
    }
}

class Use {
    void f(Outer outer) {
        outer.new Inner() {
            void run() {
                new Deep() {
                    void call() {
                        m();
                        missing();
//                      ^ J06005 qualified-anonymous-class-member-it-does-not-inherit
                    }
                };
                class Sub extends Deep {
                    void call2() {
                        m();
                        missing2();
//                      ^ J06005 qualified-anonymous-class-member-it-does-not-inherit
                    }
                }
            }
        };
    }
}
