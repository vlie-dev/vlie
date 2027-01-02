//! tests: J04007 qualified-member-marks-later-header
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=1c0676ec2a726d0e compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@13:5 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@16:22 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@16:22
// ===== file: p/Y.java =====
package p;
public class Y {}
class Helper<T> {
    static class Member {}
}
// ===== file: p/U.java =====
package p;
class First {
    Helper.Member m;
    //~^ J04007 qualified-member-marks-later-header
}
class Second extends Helper<String> {}
//~^ J04007 qualified-member-marks-later-header
