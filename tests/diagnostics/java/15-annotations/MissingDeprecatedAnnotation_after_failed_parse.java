//! tests: J15016 after-failed-parse
//! tests: J15017 after-failed-parse
//! tests: J15018 after-failed-parse
//! xlint: dep-ann, deprecation, varargs
//! verdict: javac 27.0.1.1 reject h=10c7126a365bf974 compiler.warn.missing.deprecated.annotation@10:10 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@12:30 compiler.warn.varargs.redundant.trustme.anno(compiler.misc.varargs.trustme.on.reifiable.varargs,-)@15:17 compiler.err.illegal.start.of.expr@17:17
// javac checks these annotations while it attributes, which it never does
// once the parse failed.
class Holder {
    /** @deprecated use another */
    void old() {}
//~^ J15016
    void run(@Deprecated int p) {}
//~^ J15017
    @SafeVarargs
    static void ints(int... xs) {}
//~^ J15018
    int x = 1 + ;
//~^ J01008
}
