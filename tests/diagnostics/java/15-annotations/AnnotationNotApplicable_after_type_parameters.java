//! tests: J15002 after-type-parameters-not-targeted
//! verdict: javac 27.0.1.1 reject h=289cf189a96a4173 compiler.err.annotation.type.not.applicable@12:9
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.FIELD)
@interface OnField {}

class Holder {
    // An annotation between the type parameters and the result modifies the
    // method, which a field-only target doesn't admit.
    <U> @OnField String name() {
//      ^^^^^^^^ J15002 after-type-parameters-not-targeted
        return "";
    }
}
