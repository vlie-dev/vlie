//! verdict: javac 27.0.1.1 reject h=83c23a81479a61b7 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:20 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@31:27
// A local class's methods of a name are its own and the ones it inherits
// and doesn't override. A supertype's private method is no member of it
// (JLS 8.2), so `new L2().m(1)` has only `m(String)` to reject its argument;
// and a method overrides a supertype's one whose parameter types, read as
// members of the local class, match its own (JLS 8.4.2, 8.4.8.1), so
// `add(String)` of `Strings extends ArrayList<String>` is the lone `add` of
// one parameter.
import java.util.ArrayList;

class LocalReceivers {
    void f() {
        class L1 {
            private void m(int i) {}

            void g() {
                m(1);
            }
        }
        class L2 extends L1 {
            void m(String s) {}
        }
        new L2().m(1);
        //         ^ J11003 private-method-of-a-local-supertype-is-no-member
        class Strings extends ArrayList<String> {
            @Override
            public boolean add(String s) {
                return super.add(s);
            }
        }
        new Strings().add(1);
        //                ^ J11003 local-class-override-read-through-supertype-arguments
    }
}
