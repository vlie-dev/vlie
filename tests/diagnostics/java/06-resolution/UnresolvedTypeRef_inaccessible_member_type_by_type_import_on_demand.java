//! tests: J06007 inaccessible-member-type-by-type-import-on-demand
//! verdict: javac 27.0.1.1 reject h=5b0a0b84f16b53cb compiler.err.cant.resolve(-,kindname.class)@21:20 compiler.err.cant.resolve(-,kindname.class)@24:20
// ===== file: lib/Outer.java =====
package lib;

public class Outer {
    private interface Hidden {}

    interface PackageOnly {}

    public interface Shown {}
}
// ===== file: app/Use.java =====
package app;

import lib.Outer.*;

// `import lib.Outer.*;` brings in only the member types accessible to it (JLS
// 7.5.2): neither a private one nor, from another package, a package-private
// one.
class A implements Hidden {}
                // ^ J06007 inaccessible-member-type-by-type-import-on-demand

class B implements PackageOnly {}
                // ^ J06007 inaccessible-member-type-by-type-import-on-demand

class C implements Shown {}
