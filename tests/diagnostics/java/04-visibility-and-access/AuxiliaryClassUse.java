//! tests: J04007 auxiliary-class-used-from-another-file
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=a6075c4dd45542b4 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@13:5 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@15:13 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@17:20 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@19:6
// ===== file: p/Y.java =====
package p;
public class Y {}
class Helper {
    static int v;
}
// ===== file: p/U.java =====
package p;
class U {
    Helper h;
    //~^ J04007 auxiliary-class-used-from-another-file
    int k = Helper.v;
    //~^ J04007 auxiliary-class-used-from-another-file
    Object o = new Helper();
    //~^ J04007 auxiliary-class-used-from-another-file
    p.Helper q;
    //~^ J04007 auxiliary-class-used-from-another-file
}
