//! varies: raw supertype argument
//! tests: J09017 raw-supertype-argument
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=735a3715aa35a87b compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@15:14 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@15:15
import java.util.ArrayList;
import java.util.List;

@SuppressWarnings("rawtypes")
class RawSub extends ArrayList {}

class Calls {
    static void plain(List<String> l) {}

    void run(RawSub sub) {
        plain(sub);
        //~^ J09017 raw-supertype-argument
        //~^^ J09011 invocation-argument
    }
}
