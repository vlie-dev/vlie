//! tests: J02017 strictfp-on-type-declaration
//! verdict: javac 27.0.1.1 accept h=26b2be07ccf34ead compiler.warn.strictfp@3:10 compiler.warn.strictfp@5:14 compiler.warn.strictfp@7:14 compiler.warn.strictfp@9:14 compiler.warn.strictfp@11:15
strictfp class Calc {
//~^ J02017 strictfp-on-type-declaration
    strictfp interface Shape {}
    //~^ J02017 strictfp-on-type-declaration
    strictfp enum Mode { FAST }
    //~^ J02017 strictfp-on-type-declaration
    strictfp record Point(double x) {}
    //~^ J02017 strictfp-on-type-declaration
    strictfp @interface Marker {}
    //~^ J02017 strictfp-on-type-declaration
}
