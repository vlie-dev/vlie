//! tests: J07002 annotated-inner-class
//! verdict: javac 27.0.1.1 reject h=25913b1f5f298819 compiler.err.non-static.cant.be.ref(-,kindname.variable)@10:16
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
class Outer {
    @Target(ElementType.TYPE_USE)
    @interface A {}
    class Inner {}
    static Object make() {
        return new @A Inner();
//~^ J07002 annotated-inner-class
    }
}
