//! tests: J20003 annotated-value-result
//! verdict: javac 27.0.1.1 reject h=0bf246f95fabf3e6 compiler.err.missing.ret.stmt@16:5
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.METHOD)
@interface OnMethod {}

class Results {
    // An annotation between the type parameters and `int` leaves the method
    // returning a value, so falling off its end is still an error.
    <U> @OnMethod int count(boolean b) {
        if (b) {
            return 1;
        }
    }
//  ^ J20003 annotated-value-result
}
