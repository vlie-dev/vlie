//! release: 17
//! tests: J04007 auxiliary-class-in-permits-clause
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=06112ddef792e2fd compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@11:24 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@13:17
// ===== file: p/Y.java =====
package p;
public class Y {}
non-sealed class Helper extends A {}
// ===== file: p/U.java =====
package p;
sealed class A permits Helper {}
//~^ J04007 auxiliary-class-in-permits-clause
class B extends Helper {}
//~^ J04007 auxiliary-class-in-permits-clause
