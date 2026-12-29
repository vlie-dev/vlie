//! tests: J09011 value-position
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=0afb1fcb19ecabc5 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@17:27 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@19:30 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@21:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@23:31 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@25:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@27:32 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@29:30 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@31:30 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@31:35 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@35:14 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@37:18
import java.util.ArrayList;
import java.util.List;

class Holder {
    List raw;
    List[] arr;
    static List shared;

    List get() {
        return null;
    }

    void run(Holder h, List r, boolean c) {
        List<String> a = h.raw;
        //~^ J09011 value-position
        List<String> b = this.raw;
        //~^ J09011 value-position
        List<String> d = get();
        //~^ J09011 value-position
        List<String> e = h.get();
        //~^ J09011 value-position
        List<String> f = arr[0];
        //~^ J09011 value-position
        List<String> g = Holder.shared;
        //~^ J09011 value-position
        List<String> k = c ? r : new ArrayList<String>();
        //~^ J09011 value-position
        List<String> m = c ? r : h.raw;
        //~^ J09011 value-position
        //~^^ J09011 value-position
        List<String> n;
        n = h.raw;
        //~^ J09011 value-position
        n = h.get();
        //~^ J09011 value-position
    }
}
