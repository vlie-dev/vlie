//! verdict: javac 25.0.5 reject h=b33d9af432bb6a49 compiler.err.varargs.invalid.trustme.anno(compiler.misc.varargs.trustme.on.non.varargs.meth,-)@5:17 compiler.err.varargs.invalid.trustme.anno(compiler.misc.varargs.trustme.on.virtual.varargs,-)@8:10 compiler.err.varargs.invalid.trustme.anno(compiler.misc.varargs.trustme.on.non.varargs.meth,-)@11:5
import java.util.List;
class Holder {
    @SafeVarargs
    static void fixed(String[] values) {}
    //~^ J15039 fixed-arity-method
    @SafeVarargs
    void overridable(List<String>... values) {}
    //~^ J15039 overridable-varargs-method
    @SafeVarargs
    Holder(int count) {}
    //~^ J15039 fixed-arity-constructor
}
