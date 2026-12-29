//! release: 16
//! tests: J04007 auxiliary-class-in-permits-clause-below-17
//! xlint: auxiliaryclass
//! verdict: javac 25.0.5 reject h=8b958117175916a4 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@11:1 compiler.err.sealed.class.must.have.subclasses@11:8 compiler.err.expected@11:15 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@13:17
// ===== file: p/Y.java =====
package p;
public class Y {}
class Helper {}
// ===== file: p/U.java =====
package p;
sealed class A permits Helper {}
//~^ J27003
class B extends Helper {}
