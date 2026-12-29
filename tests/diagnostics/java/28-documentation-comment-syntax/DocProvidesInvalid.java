//! tests: J28030 provides-outside-module
//! tests: J28031 uses-outside-module
//! tests: J28032 service-not-found
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=8142c2534376b779 compiler.err.dc.invalid.provides@8:4 compiler.err.dc.invalid.uses@12:8 compiler.err.dc.invalid.uses@17:8 compiler.err.dc.service.not.found@17:8 compiler.err.dc.ref.not.found@17:14

/** Holds.
 * @provides java.lang.Runnable a class provides nothing */
//~^ J28030 provides-outside-module
class DocProvidesInvalid {
    /** F.
     * @uses java.lang.Runnable a field uses nothing */
    //~^ J28031 uses-outside-module
    int f;

    /** G.
     * @uses Nope */
    //~^ J28031 uses-outside-module
    //~^^ J28032 service-not-found
    //~^^^ J28023 reference-names-nothing
    int g;
}
