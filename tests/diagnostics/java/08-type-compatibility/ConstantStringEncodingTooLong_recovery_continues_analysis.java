//! verdict: javac 27.0.1.1 reject h=f1d6ea5b0575b6a1 compiler.err.limit.string.overflow@11:12
class ConstantStringEncodingTooLongRecovery {
    static final String W16 = "\u0800\u0800\u0800\u0800\u0800\u0800\u0800\u0800"
        + "\u0800\u0800\u0800\u0800\u0800\u0800\u0800\u0800";
    static final String W256 = W16 + W16 + W16 + W16 + W16 + W16 + W16 + W16
        + W16 + W16 + W16 + W16 + W16 + W16 + W16 + W16;
    static final String W4096 = W256 + W256 + W256 + W256 + W256 + W256 + W256 + W256
        + W256 + W256 + W256 + W256 + W256 + W256 + W256 + W256;
    static final String HALF = W4096 + W4096 + W4096;

    static class First {
//~^ J08041 recovery-continues-analysis
        static final String A = HALF + HALF;
    }

    // javac writes no class file after the first error.
    static class Second {
        static final String B = HALF + HALF;
    }
}
