//! tests: J28026 value-not-a-constant
//! tests: J28026 value-not-allowed-here
//! tests: J28026 value-bad-format
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=3d6ff4cb0fadd90a compiler.err.dc.value.not.allowed.here@9:18 compiler.err.dc.value.not.allowed.here@13:16 compiler.err.dc.value.not.a.constant@17:27 compiler.err.dc.value.not.a.constant@21:25 compiler.err.dc.value.bad.format@25:34

/** Holds. */
class DocValueTagInvalid {
    /** Variable {@value} */
    //~^ J28026 value-not-allowed-here
    static int count = 1;

    /** Method {@value} */
    //~^ J28026 value-not-allowed-here
    void run() {}

    /** Names a variable: {@value #count} */
    //~^ J28026 value-not-a-constant
    int a;

    /** Names a method: {@value #run} */
    //~^ J28026 value-not-a-constant
    int b;

    /** Two conversions: {@value %d%d #K} */
    //~^ J28026 value-bad-format
    static final int K = 1;
}
