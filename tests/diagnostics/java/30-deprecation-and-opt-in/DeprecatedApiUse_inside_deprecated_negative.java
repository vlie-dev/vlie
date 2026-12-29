//! tests: J30002 use-inside-a-deprecated-declaration
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=93fc0f127dc8d188
// ===== file: p/Legacy.java =====
package p;

public class Legacy {
    @Deprecated
    public void dep() {}
}
// ===== file: p/Use.java =====
package p;

class Use {
    @Deprecated
    void run(Legacy legacy) {
        legacy.dep();
    }

    @Deprecated
    static class Older {
        void run(Legacy legacy) {
            legacy.dep();
        }
    }
}
