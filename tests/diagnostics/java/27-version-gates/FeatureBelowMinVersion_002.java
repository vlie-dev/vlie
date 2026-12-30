//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=d96995ee18f69dbb compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.varargs.invalid.trustme.anno(compiler.misc.varargs.trustme.on.virtual.varargs.final.only,-)@6:18
class Trusted {
    @SafeVarargs
    private void all(java.util.List<String>... lists) {}
//               ^^^ J27014 safevarargs-on-a-private-method-below-release-9
}
