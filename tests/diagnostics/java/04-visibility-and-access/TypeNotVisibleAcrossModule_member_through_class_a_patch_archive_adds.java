//! source: 27
//! options: --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04002 member-through-class-of-package-a-patch-archive-adds
//! verdict: javac 27.0.1.1 reject h=210408fb57befe89 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.not.exported.from.unnamed,-)@27:33 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.not.exported.from.unnamed,-)@32:40
// ===== file: patcharchive/java.base/newpkg/Extra.java =====
// The archive patches `newpkg` and `sun.nio.ch.Added` into `java.base`. The
// options export `sun.nio.ch` to the unnamed module and not `newpkg`, so the
// members reached through `Added`'s signature are of a class it can't see.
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
        //~^ J04002 member-through-class-of-package-a-patch-archive-adds
    }

    int read() {
        return sun.nio.ch.Added.extra().size;
        //~^ J04002 member-through-class-of-package-a-patch-archive-adds
    }
}
