//! verdict: javac 27.0.1.1 reject h=e1403ba158578199 compiler.err.limit.string.overflow@11:12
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

    static class Second {
//~^ J08041
        static final String B = HALF + HALF;
    }
}
