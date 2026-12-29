//! tests: J30002 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=df283d9f40c49a8d
// ===== file: p/Legacy.java =====
package p;

public class Legacy {
    @Deprecated
    public void dep() {}
}
// ===== file: p/Use.java =====
package p;

class Use {
    void run(Legacy legacy) {
        legacy.dep();
    }
}
