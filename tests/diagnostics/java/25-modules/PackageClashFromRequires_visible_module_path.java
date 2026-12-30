//! verdict: javac 27.0.1.1 reject h=fb038f79ea69da30 compiler.err.package.clash.from.requires@11:1
// ===== file: modulepath/liba/module-info.java =====
module liba { exports shared; }
// ===== file: modulepath/liba/shared/A.java =====
package shared; public class A {}
// ===== file: modulepath/libb/module-info.java =====
module libb { exports shared; }
// ===== file: modulepath/libb/shared/B.java =====
package shared; public class B {}
// ===== file: m/module-info.java =====
module m { requires liba; requires libb; }
//~^ J25007 package-exported-by-two-required-modules
