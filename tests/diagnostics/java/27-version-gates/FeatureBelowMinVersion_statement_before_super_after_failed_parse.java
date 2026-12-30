//! release: 21
//! tests: J27014 statement-before-super-after-failed-parse
//! verdict: javac 27.0.1.1 reject h=85430f2c7c365e3c compiler.err.feature.not.supported.in.source(compiler.misc.feature.flexible.constructors,-)@9:14 compiler.err.illegal.start.of.expr@12:17
// javac checks a statement before `super()` while it attributes, which it
// never does once the parse failed.
class T {
    T() {
        int y = 1;
        super();
//~^ J27014
    }
    int x = 1 + ;
//~^ J01008
}
