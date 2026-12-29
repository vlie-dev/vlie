//! tests: J15002 exception-parameter-not-targeted
//! tests: J15002 enhanced-for-variable-not-targeted
//! tests: J15002 lambda-parameter-not-targeted
//! verdict: javac 27.0.1.1 reject h=f2f7c35eeb8192bf compiler.err.annotation.type.not.applicable@22:18 compiler.err.annotation.type.not.applicable@26:18 compiler.err.annotation.type.not.applicable@32:14 compiler.err.annotation.type.not.applicable@35:14 compiler.err.annotation.type.not.applicable@40:31 compiler.err.annotation.type.not.applicable@42:34 compiler.err.annotation.type.not.applicable@44:53
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.function.IntBinaryOperator;
import java.util.function.IntUnaryOperator;

@Target(ElementType.FIELD)
@interface OnField {}

@Target(ElementType.LOCAL_VARIABLE)
@interface OnLocal {}

@Target(ElementType.PARAMETER)
@interface OnParameter {}

class Contexts {
    void caught() {
        try {
        } catch (@OnLocal RuntimeException e) {
//~^ J15002 exception-parameter-not-targeted
        }
        try {
        } catch (@OnField IllegalStateException | IllegalArgumentException e) {
//~^ J15002 exception-parameter-not-targeted
        }
    }

    void loops(int[] values) {
        for (@OnField int v : values) {
//~^ J15002 enhanced-for-variable-not-targeted
        }
        for (@OnParameter int v : values) {
//~^ J15002 enhanced-for-variable-not-targeted
        }
    }

    IntUnaryOperator local = (@OnLocal int x) -> x;
//~^ J15002 lambda-parameter-not-targeted
    IntUnaryOperator implicit = (@OnField var x) -> x;
//~^ J15002 lambda-parameter-not-targeted
    IntBinaryOperator second = (@OnParameter int x, @OnField int y) -> x;
//~^ J15002 lambda-parameter-not-targeted
}
