//! verdict: javac 27.0.1.1 reject h=7885cc61b43c73da compiler.err.limit.string@18:45
// ===== file: classpath/api/p/Big.java =====
package p;

public class Big {
    public static final String S16 = "aaaaaaaaaaaaaaaa";
    public static final String S256 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16
        + S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    public static final String S4096 = S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256
        + S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256;
    public static final String HALF = S4096 + S4096 + S4096 + S4096
        + S4096 + S4096 + S4096 + S4096 + S4096;
}
// ===== file: Use.java =====
import p.Big;

class Use {
    static final String TOO_LONG = Big.HALF + Big.HALF;
//                                 ^ J08040 binary-constant
}
