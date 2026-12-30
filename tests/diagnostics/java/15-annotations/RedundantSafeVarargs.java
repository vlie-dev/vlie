//! tests: J15018 reifiable-varargs-element
//! xlint: varargs
//! verdict: javac 27.0.1.1 accept h=0e497007e08b2190 compiler.warn.varargs.redundant.trustme.anno(compiler.misc.varargs.trustme.on.reifiable.varargs,-)@6:17 compiler.warn.varargs.redundant.trustme.anno(compiler.misc.varargs.trustme.on.reifiable.varargs,-)@9:17 compiler.warn.varargs.redundant.trustme.anno(compiler.misc.varargs.trustme.on.reifiable.varargs,-)@12:17
class Holder {
    @SafeVarargs
    static void ints(int... xs) {}
    //~^ J15018 reifiable-varargs-element
    @SafeVarargs
    static void strings(String... xs) {}
    //~^ J15018 reifiable-varargs-element
    @SafeVarargs
    static void wild(java.util.List<?>... xs) {}
    //~^ J15018 reifiable-varargs-element
}
