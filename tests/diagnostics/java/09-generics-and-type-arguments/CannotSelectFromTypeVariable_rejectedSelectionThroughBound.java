//! tests: J09001 selection-through-bound-checked
//! verdict: javac 27.0.1.1 reject h=bf09d836a70f2da0 compiler.err.non-static.cant.be.ref(-,kindname.method)@17:10 compiler.err.non-static.cant.be.ref(-,kindname.variable)@19:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@21:14 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:21 compiler.err.unreported.exception.need.to.catch.or.throw@25:13 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@27:10 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@29:10 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@31:21 compiler.err.report.access@33:10 compiler.err.report.access@35:18 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@37:17 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@39:32 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@43:10
import java.io.IOException;
interface Named { static String id() { return "n"; } }
class Bound {
    int im() { return 0; }
    int fi;
    static int sm(int x) { return x; }
    static int sf;
    static void io() throws IOException {}
    private static void hidden() {}
    private static int secret;
    static class Member { static class Deeper {} }
}
class Holder<T extends Bound> {
    void members() {
        T.im();
//      ^ J07001
        int a = T.fi;
//              ^ J07001
        T.sm("x");
//           ^ J11003
        String s = T.sf;
//                 ^ J08001
        T.io();
//      ^ J23001
        T.absent();
//      ^ J09001 member-absent-from-bound
        T.fi();
//      ^ J09001 field-invoked
        Object o = T.im;
//                 ^ J09001 method-read-as-field
        T.hidden();
//      ^ J09001 private-method
        int p = T.secret;
//              ^ J09001 private-field
        T.Member.nope();
//      ^ J06005
        int q = T.Member.Deeper.nope;
//              ^ J06006
    }
    <V extends Bound & Named> void intersection() {
        V.id();
//      ^ J09001 interface-static-not-inherited
    }
}
