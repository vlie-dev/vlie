//! tests: J09017 raw-argument
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=a4a4b6de0d967e9b compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@16:13 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@16:14 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@23:14 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@23:15 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@26:12 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@26:13 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@29:9 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@29:19 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@32:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@32:51
import java.util.ArrayList;
import java.util.List;

class Calls {
    static void plain(List<String> l) {}

    static <E> void gen(List<E> l, E e) {}

    Calls(List<String> l) {}

    @SuppressWarnings("rawtypes")
    Calls(List raw, int i) {
        this(raw);
        //~^ J09017 raw-argument
        //~^^ J09011 invocation-argument
    }

    @SuppressWarnings("rawtypes")
    void run(List raw) {
        plain(raw);
        //~^ J09017 raw-argument
        //~^^ J09011 invocation-argument
        gen(raw, "x");
        //~^ J09017 raw-argument
        //~^^ J09011 invocation-argument
        new Calls(raw);
        //~^ J09017 raw-argument
        //~^^ J09011 invocation-argument
        List<String> copy = new ArrayList<String>(raw);
        //~^ J09017 raw-argument
        //~^^ J09011 invocation-argument
    }
}
