//! tests: J08001 on-demand-type-beside-java-lang-type-of-later-release
//! expect: none
//! release: 21
//! verdict: javac 27.0.1.1 accept h=631b2327a26f1b72
// ===== file: lib/IO.java =====
package lib;

public class IO {
    public void fromLib() {}
}
// ===== file: app/Use.java =====
package app;

import lib.*;

// Release 21 has no `java.lang.IO`, so the implicit `import java.lang.*;`
// brings in no `IO` beside `lib.IO` and `C` extends `lib.IO`.
class C extends IO {}

class Use {
    static lib.IO up() {
        C c = new C();
        c.fromLib();
        return c;
    }
}
