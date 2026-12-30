//! tests: J01048 annotation-after-constructor-type-parameters
//! verdict: javac 27.0.1.1 reject h=5d5356bedb31cee6 compiler.err.illegal.start.of.expr@12:9
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target({ElementType.METHOD, ElementType.CONSTRUCTOR})
@interface OnMember {}

class Box {
    // A constructor has no result, so nothing may stand between its type
    // parameters and its name.
    <U> @OnMember Box() {}
//      ^ J01048 annotation-after-constructor-type-parameters
}
