//! source: 27
//! options: --add-exports java.base/sun.nio.ch=ALL-UNNAMED --add-exports java.base/newpkg=ALL-UNNAMED
//! tests: J04002 member-through-class-of-package-a-patch-archive-adds-exported
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3c200c9835a4439d
// ===== file: patcharchive/java.base/newpkg/Extra.java =====
// The archive patches `newpkg` and `sun.nio.ch.Added` into `java.base`, and
// the options export both packages to the unnamed module.
package newpkg;

public class Extra {
    public int size;

    public void m() {}
}
// ===== file: patcharchive/java.base/sun/nio/ch/Added.java =====
package sun.nio.ch;

public class Added {
    public static newpkg.Extra extra() {
        return null;
    }
}
// ===== file: Use.java =====
class Use {
    void call() {
        sun.nio.ch.Added.extra().m();
    }

    int read() {
        return sun.nio.ch.Added.extra().size;
    }
}
