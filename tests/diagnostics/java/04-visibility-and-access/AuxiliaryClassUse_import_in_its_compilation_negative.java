//! tests: J04007 auxiliary-class-imported-in-its-compilation
//! expect: none
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=4640f14508ca9c00 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@20:9 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@20:9 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@21:9
// javac checks an import before any header of its file's classes, and marks
// a class of the same compilation auxiliary only once its header completes,
// so whether an import of it warns depends on whether the auxiliary class's
// file came first. javac's verdict here, with Y.java first, warns on the
// imports, and Vlie leaves them out, as it leaves out the first class's
// header (ADR-0580).
// ===== file: p/Y.java =====
package p;
public class Y {}
class Helper {
    static class Inner {}
}
// ===== file: p/U.java =====
package p;

import p.Helper.Inner;
import p.Helper.*;

class U {
    Inner inner;
}
