//! tests: J04007 auxiliary-annotation-used-from-another-file
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=40156b71b2db1ba8 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@9:2
// ===== file: p/Y.java =====
package p;
public class Y {}
@interface Marker {}
// ===== file: p/package-info.java =====
@Marker
//~^ J04007 auxiliary-annotation-used-from-another-file
package p;
