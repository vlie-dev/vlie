//! tests: J28027 param-on-declaration-without-parameters
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=0d7971a81c821df4 compiler.err.dc.invalid.param@6:4 compiler.err.dc.invalid.param@10:8 compiler.err.dc.invalid.param@15:8 compiler.err.dc.invalid.param@20:8

/** Holds.
 * @param x a class has no value parameter */
//~^ J28027 param-on-declaration-without-parameters
class DocParamInvalid {
    /** F.
     * @param x a field has none */
    //~^ J28027 param-on-declaration-without-parameters
    int f;

    /** E.
     * @param x an enum has none */
    //~^ J28027 param-on-declaration-without-parameters
    enum E { X }

    /** A.
     * @param x an annotation has none */
    //~^ J28027 param-on-declaration-without-parameters
    @interface A {}
}
