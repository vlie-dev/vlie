//! tests: J09012 functional-operand
//! xlint: unchecked
//! expect: none
//! verdict: javac 27.0.1.1 accept h=06449920572a44fe
import java.util.function.Function;

class Stubs {
    interface Answer<T> {
        T answer(Object invocation);
    }

    interface Stubbing<T> {
        Stubbing<T> willAnswer(Answer<?> answer);
    }

    static <T> Stubbing<T> given(T call) {
        return null;
    }

    static void take(Object any) {}

    void stub() {
        given("x").willAnswer((Answer<String>) invocation -> "y");
        given("x").willAnswer((Answer<String>) invocation -> {
            return "y";
        });
        take((Function<String, Integer>) String::length);
        Object o = (Answer<Integer>) invocation -> 1;
    }
}
