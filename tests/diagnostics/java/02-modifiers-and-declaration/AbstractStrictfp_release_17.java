//! release: 17
//! verdict: javac 27.0.1.1 reject h=514b17069c72baa4 compiler.err.illegal.combination.of.modifiers@4:28 compiler.warn.strictfp@4:28 compiler.err.illegal.combination.of.modifiers@6:26 compiler.warn.strictfp@6:26
abstract class Actions {
    abstract strictfp void act(); //~ J02014 abstract-strictfp-method
    //~^ J02017 strictfp-on-method
    native strictfp void run(); //~ J02009 native-strictfp-method
    //~^ J02017 strictfp-on-method
}
