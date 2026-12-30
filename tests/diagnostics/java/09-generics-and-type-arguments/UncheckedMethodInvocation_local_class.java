//! tests: J09017 local-class-member
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=b41d49a25327b239 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@13:22 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@13:23
import java.util.List;

class Calls {
    @SuppressWarnings("rawtypes")
    void run(List raw) {
        class Local {
            void plain(List<String> l) {}

            void again() {
                plain(raw);
                //~^ J09017 local-class-member
                //~^^ J09011 invocation-argument
            }
        }
    }
}
