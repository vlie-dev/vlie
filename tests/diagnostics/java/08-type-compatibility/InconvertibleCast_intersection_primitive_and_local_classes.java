//! tests: J08007 intersection-primitive-and-local-inconvertible
//! verdict: javac 27.0.1.1 reject h=d281d76ecf1619ac compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@21:38 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:38 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@25:38 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:38 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@29:30 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@31:24 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@33:24 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@35:24 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@37:24 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@39:39

import java.io.Serializable;

class CastsInconvertible {
    <T, S extends String> void badCasts(
            Object o, Comparable<T> comp, Comparable<?> compStar, S strTp) {
        final class LocalFinal {}
        record LocalRec(int x) {}
        enum LocalEnum { A }
        enum LocalEnumWithBody { A {} }
        interface LocalIface {}
        var anon = new Object() {};

        LocalFinal lf = (LocalFinal) o;
        LocalRec lr = (LocalRec) o;
        LocalEnum le = (LocalEnum) o;
        LocalEnumWithBody leb = (LocalEnumWithBody) o;

        LocalIface c1 = (LocalIface) lf;
        //~^ J08007 intersection-primitive-and-local-inconvertible
        LocalIface c2 = (LocalIface) lr;
        //~^ J08007 intersection-primitive-and-local-inconvertible
        LocalIface c3 = (LocalIface) le;
        //~^ J08007 intersection-primitive-and-local-inconvertible
        LocalIface c4 = (LocalIface) leb;
        //~^ J08007 intersection-primitive-and-local-inconvertible
        String c5 = (String) anon;
        //~^ J08007 intersection-primitive-and-local-inconvertible
        int i1 = (int) (String & Serializable) o;
        //~^ J08007 intersection-primitive-and-local-inconvertible
        int i2 = (int) comp;
        //~^ J08007 intersection-primitive-and-local-inconvertible
        int i3 = (int) compStar;
        //~^ J08007 intersection-primitive-and-local-inconvertible
        int i4 = (int) strTp;
        //~^ J08007 intersection-primitive-and-local-inconvertible
        LocalFinal lf2 = (LocalFinal) (Runnable & Serializable) o;
        //~^ J08007 intersection-primitive-and-local-inconvertible
    }
}
