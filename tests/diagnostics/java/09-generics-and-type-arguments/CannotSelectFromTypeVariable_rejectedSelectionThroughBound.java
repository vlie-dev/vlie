//! tests: J09001 selection-through-bound-checked
//! verdict: javac 25.0.5 reject h=f4aac3d141979ec4 compiler.err.non-static.cant.be.ref(-,kindname.method)@16:10 compiler.err.non-static.cant.be.ref(-,kindname.variable)@18:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:14 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:21 compiler.err.unreported.exception.need.to.catch.or.throw@24:13 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@26:10 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@28:10 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@30:21 compiler.err.report.access@32:10 compiler.err.report.access@34:18 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@38:10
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
    }
    <V extends Bound & Named> void intersection() {
        V.id();
//      ^ J09001 interface-static-not-inherited
    }
}
