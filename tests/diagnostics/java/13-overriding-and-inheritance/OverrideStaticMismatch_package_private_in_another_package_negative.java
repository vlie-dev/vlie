//! tests: J13013 package-private-in-another-package
//! expect: none
//! verdict: javac 25.0.5 accept h=5a1d4f48ca4fc424
// A package-private method is inherited only within its own package (JLS
// 8.4.8.1), so an instance `before()` in another package overrides no static
// `before()` of the superclass (REQ-6894). junit's
// `SubclassWithNonStaticPackagePrivateBeforeMethod` is the shape.
// ===== file: base/Base.java =====
package base;

public class Base {
    static void before() {}
}
// ===== file: other/Other.java =====
package other;

public class Other extends base.Base {
    void before() {}
}
