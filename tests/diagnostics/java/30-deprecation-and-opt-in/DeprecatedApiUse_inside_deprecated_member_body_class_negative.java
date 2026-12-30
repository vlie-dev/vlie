//! tests: J30002 use-inside-a-deprecated-member-body-class
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=3a881f9bae83d1be
// javac suppresses `deprecation` inside a deprecated declaration, and a
// class its body or initializer declares is inside it: a deprecated enum
// constant's body and an anonymous class in a deprecated method.
// ===== file: p/Legacy.java =====
package p;

public class Legacy {
    @Deprecated
    public void dep() {}
}
// ===== file: p/Use.java =====
package p;

enum Use {
    @Deprecated
    OLD {
        @Override
        void run(Legacy legacy) {
            legacy.dep();
        }
    };

    abstract void run(Legacy legacy);

    @Deprecated
    static Runnable later(Legacy legacy) {
        return new Runnable() {
            @Override
            public void run() {
                legacy.dep();
            }
        };
    }
}
