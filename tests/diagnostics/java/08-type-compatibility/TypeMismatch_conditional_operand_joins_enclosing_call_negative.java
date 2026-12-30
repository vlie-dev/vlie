//! tests: J08001 conditional-operand-joins-enclosing-call-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4e636edabf176255
// The operands solved with the enclosing call give it the type javac
// infers, so the results fit their targets.
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

class Box<T extends Number> {
    Box() { }
}

class ConditionalOperandTypes {
    static <E extends Number> E unbox(Box<? extends E> box) { return null; }

    static <T extends Number> Box<T> make() { return null; }

    static <T> T id(T t) { return t; }

    void m(boolean flag) {
        Number number = unbox(flag ? new Box<>() : make());
        Integer integer = unbox(flag ? new Box<Integer>() : make());
        List<String> strings = id(flag ? Collections.emptyList() : new ArrayList<>());
    }
}
