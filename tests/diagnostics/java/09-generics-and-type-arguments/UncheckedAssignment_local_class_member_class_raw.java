//! tests: J09011 local-class-member-class-raw
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=68803b37f744a5bc compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@17:27 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@20:38 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@23:27 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@31:35
import java.util.List;

class Out<T> {
    class In {
        List<T> f;
    }
}

@SuppressWarnings("rawtypes")
class Uses {
    void qualified() {
        class Loc<X> extends Out<X> {}
        Loc.In j = null;
        List<String> b = j.f;
//                        ^ J09011 local-class-member-class-raw
        Loc raw = new Loc();
        List<String> c = raw.new In().f;
//                                   ^ J09011 local-class-member-class-raw
        var v = raw.new In();
        List<String> d = v.f;
//                        ^ J09011 local-class-member-class-raw
    }

    void anonymous() {
        Object o = new Out() {
            void r() {
                In y = new In();
                List<String> l = y.f;
//                                ^ J09011 local-class-member-class-raw
            }
        };
    }
}
