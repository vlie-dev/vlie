//! tests: J09016 safe-varargs-callee
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=5b4be1358d323397
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

interface Adder<E> {
    @SuppressWarnings("unchecked")
    Adder<E> add(E... es);
}

class SafeAdder<E> implements Adder<E> {
    @SafeVarargs
    public final SafeAdder<E> add(E... es) {
        return this;
    }
}

class Calls {
    @SafeVarargs
    static <T> void statics(T... ts) {}

    @SafeVarargs
    final <T> void finals(T... ts) {}

    @SafeVarargs
    private <T> void privates(T... ts) {}

    @SafeVarargs
    Calls(List<String>... ls) {}

    void run(List<String> a, SafeAdder<List<String>> adder) {
        adder.add(a, a);
        statics(a, a);
        finals(a, a);
        privates(a, a);
        new Calls(a, a);
        List<List<String>> both = Arrays.asList(a, a);
        Collections.addAll(new ArrayList<List<String>>(), a, a);
    }
}
