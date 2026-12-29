//! tests: J08001 local-class-own-method-call
//! verdict: javac 27.0.1.1 reject h=75416eaec87ee549 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@15:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:30 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:34 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:29
// A local or an anonymous class's own method, called by its simple name, has
// its declared return type, as a call through `this` does.
import java.util.List;

class Calls {
    void m() {
        class Local {
            String name() { return ""; }

            List<String> names() { return null; }

            void use() {
                int a = name();
//                      ^ J08001 local-class-own-method-call
                int b = names();
//                      ^ J08001 local-class-own-method-call
                int c = this.name();
//                      ^ J08001 local-class-own-method-call
            }
        }
        Object o = new Object() {
            String name() { return ""; }

            void use() {
                int a = name();
//                      ^ J08001 local-class-own-method-call
            }
        };
    }
}
