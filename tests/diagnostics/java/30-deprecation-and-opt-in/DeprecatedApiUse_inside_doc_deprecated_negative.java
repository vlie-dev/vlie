//! tests: J30002 use-inside-a-deprecated-declaration
//! expect: none
//! xlint: deprecation
//! options: -Xlint:-dep-ann
//! verdict: javac 27.0.1.1 accept h=0a907c91a5323cef
// javac suppresses `deprecation` inside a declaration its doc comment
// deprecates, as inside one `@Deprecated` marks (`Lint.augment`).
// ===== file: p/Legacy.java =====
package p;

public class Legacy {
    @Deprecated
    public static void dep() {}
}
// ===== file: q/Use.java =====
package q;

import p.Legacy;

class Use {
    /** @deprecated */
    void method() {
        Legacy.dep();
    }

    /** @deprecated */
    Runnable field = () -> Legacy.dep();

    /** @deprecated */
    Use() {
        Legacy.dep();
    }

    /** @deprecated */
    static class Nested {
        void run() {
            Legacy.dep();
        }
    }

    enum E {
        /** @deprecated */
        A {
            void run() {
                Legacy.dep();
            }
        }
    }
}
