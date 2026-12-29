//! tests: J08001 constructor-type-variable-in-its-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8e8606e7d79d24e4
import java.util.function.UnaryOperator;

class Holder {
    private final Object value;

    <T> Holder(T value, UnaryOperator<T> step) {
        T copy = value;
        T next = step.apply(copy);
        this.value = next;
    }
}
