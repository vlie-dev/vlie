//! tests: J04007 auxiliary-class-qualifying-a-nested-class
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=d84dffe2a6d67ccf compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@14:5 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@16:6 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@19:24
// ===== file: p/Y.java =====
package p;
public class Y {}
class Helper {
    static class Inner {}
    @interface Tag {}
}
// ===== file: p/U.java =====
package p;
class U {
    Helper.Inner field;
    //~^ J04007 auxiliary-class-qualifying-a-nested-class
    @Helper.Tag
    //~^ J04007 auxiliary-class-qualifying-a-nested-class
    void m() {
        Object o = new Helper.Inner();
        //~^ J04007 auxiliary-class-qualifying-a-nested-class
    }
}
