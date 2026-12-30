//! tests: J13013 package-private-in-another-package
//! verdict: javac 27.0.1.1 reject h=4dc597f7f5aac1c5 compiler.err.override.meth(compiler.misc.cant.override,-)@17:10
// A package-private method is inherited within its own package (JLS
// 8.4.8.1), so an instance `before()` of a subclass in that package
// overrides the static `before()` of its superclass, which is an error
// (REQ-6894).
// ===== file: base/Base.java =====
package base;

public class Base {
    static void before() {}
}
// ===== file: base/Same.java =====
package base;

public class Same extends Base {
    void before() {}
//~^ J13013 package-private-in-another-package
}
