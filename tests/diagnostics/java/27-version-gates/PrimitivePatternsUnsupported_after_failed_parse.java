//! release: 21
//! tests: J27013 after-failed-parse
//! verdict: javac 27.0.1.1 reject h=952776ed13bcbe21 compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@7:47 compiler.err.illegal.start.of.expr@9:17
// javac checks a primitive pattern while it attributes, which it never does
// once the parse failed.
class T {
    boolean f(Object o) { return o instanceof int i; }
//~^ J27013
    int x = 1 + ;
//~^ J01008
}
