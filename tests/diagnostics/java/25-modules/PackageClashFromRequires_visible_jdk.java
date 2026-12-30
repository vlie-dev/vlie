//! verdict: javac 27.0.1.1 reject h=2b9dfbe172b259e2 compiler.err.package.clash.from.requires@7:1
// ===== file: a/module-info.java =====
module a { exports java.sql; }
// ===== file: a/java/sql/Extra.java =====
package java.sql; public class Extra {}
// ===== file: m/module-info.java =====
module m { requires java.sql; requires a; }
//~^ J25007 package-exported-by-two-required-modules
