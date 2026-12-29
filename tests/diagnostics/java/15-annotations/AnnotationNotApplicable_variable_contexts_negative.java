//! tests: J15002 exception-parameter-target
//! tests: J15002 enhanced-for-variable-target
//! tests: J15002 lambda-parameter-target
//! tests: J15002 element-value-annotation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5abb9c43b1bb3334
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.function.IntUnaryOperator;

@Target(ElementType.FIELD)
@interface OnField {}

@Target(ElementType.LOCAL_VARIABLE)
@interface OnLocal {}

@Target(ElementType.PARAMETER)
@interface OnParameter {}

@Target(ElementType.METHOD)
@interface Holder {
    OnField value();
}

class Contexts {
    void caught() {
        try {
        } catch (@OnParameter RuntimeException e) {
        }
    }

    void loops(int[] values) {
        for (@OnLocal int v : values) {
        }
    }

    IntUnaryOperator explicit = (@OnParameter int x) -> x;
    IntUnaryOperator implicit = (@OnParameter var x) -> x;

    @Holder(@OnField)
    void held() {}
}
