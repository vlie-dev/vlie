//! release: 8
//! compilation: J33005 J33006 J33007
//! tests: J27014 attributed-feature-after-failed-parse
//! verdict: javac 27.0.1.1 reject h=d15070e5077aa43d compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.varargs.invalid.trustme.anno(compiler.misc.varargs.trustme.on.virtual.varargs.final.only,-)@13:18 compiler.err.cant.apply.diamond.1(compiler.misc.feature.not.supported.in.source,-)@15:35 compiler.err.illegal.start.of.expr@17:17
// javac checks `@SafeVarargs` on a private method and a diamond on an
// anonymous class while it attributes, which it never does once the parse
// failed.
import java.util.ArrayList;
import java.util.List;

class T {
    @SafeVarargs
    private void f(List<String>... a) {}
//~^ J27014
    List<String> l = new ArrayList<>() {};
//~^ J27014
    int x = 1 + ;
//~^ J01008
}
