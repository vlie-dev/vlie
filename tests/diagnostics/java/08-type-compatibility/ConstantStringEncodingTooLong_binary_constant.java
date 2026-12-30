//! verdict: javac 27.0.1.1 reject h=7606518bb49c2eb0 compiler.err.limit.string.overflow@17:1
// ===== file: classpath/api/p/Wide.java =====
package p;

public class Wide {
    public static final String W16 = "\u0800\u0800\u0800\u0800\u0800\u0800\u0800\u0800"
        + "\u0800\u0800\u0800\u0800\u0800\u0800\u0800\u0800";
    public static final String W256 = W16 + W16 + W16 + W16 + W16 + W16 + W16 + W16
        + W16 + W16 + W16 + W16 + W16 + W16 + W16 + W16;
    public static final String W4096 = W256 + W256 + W256 + W256 + W256 + W256 + W256 + W256
        + W256 + W256 + W256 + W256 + W256 + W256 + W256 + W256;
    public static final String HALF = W4096 + W4096 + W4096;
}
// ===== file: Use.java =====
import p.Wide;

class Use {
//~^ J08041 binary-constant
    static final String TOO_WIDE = Wide.HALF + Wide.HALF;
}
