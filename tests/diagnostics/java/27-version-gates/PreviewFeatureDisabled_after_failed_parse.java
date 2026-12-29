//! tests: J27011 after-failed-parse
//! verdict: javac 27.0.1.1 reject h=9c9216b9e188300a compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@6:47 compiler.err.illegal.start.of.expr@8:17
// javac checks a preview feature's use while it attributes, which it never
// does once the parse failed.
class T {
    boolean f(Object o) { return o instanceof int i; }
//~^ J27011
    int x = 1 + ;
//~^ J01008
}
