//! tests: J04007 auxiliary-class-imported-from-another-compilation
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=b53e946194d9cd73 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@21:9 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@21:9 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@23:9 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@26:17
// An auxiliary class that another compilation declares reaches javac as a
// class file, which marks it auxiliary as soon as javac reads it, so a
// single-type import of its member and an on-demand import of its members
// warn at the class, and so does the first class's raw supertype,
// whatever the order of the compilation's files.
// ===== file: lib/p/Y.java =====
// MODULE: :lib ->
package p;
public class Y {}
class Helper {
    static class Inner {}
}
class Base {}
// ===== file: app/p/U.java =====
// MODULE: :app -> :lib
package p;

import p.Helper.Inner;
//      ^^^^^^^ J04007 auxiliary-class-imported-from-another-compilation
import p.Helper.*;
//      ^^^^^^^ J04007 auxiliary-class-imported-from-another-compilation

class U extends Base {
//              ^^^^ J04007 auxiliary-class-imported-from-another-compilation
    Inner inner;
}
