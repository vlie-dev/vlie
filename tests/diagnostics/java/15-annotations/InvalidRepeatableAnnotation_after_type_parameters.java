//! tests: J15006 repeated-after-type-parameters
//! verdict: javac 27.0.1.1 reject h=1f4aa669ca33ae07 compiler.err.duplicate.annotation.missing.container@12:19
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.METHOD)
@interface OnMethod {}

class Holder {
    // The annotations among the modifiers and the ones after the type
    // parameters all modify the one method.
    @OnMethod <U> @OnMethod void twice() {}
//                ^^^^^^^^^ J15006 repeated-after-type-parameters
}
