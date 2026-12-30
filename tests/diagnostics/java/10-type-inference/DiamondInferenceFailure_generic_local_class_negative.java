//! tests: J10001 generic-local-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=47793f9c327d8213
import java.util.ArrayList;
import java.util.Collection;

class Copies {
    static int size() {
        class TestArrayList<E> extends ArrayList<E> {}
        TestArrayList<String> copy = new TestArrayList<>();
        Collection<Integer> numbers = new TestArrayList<>();
        return copy.size() + numbers.size();
    }
}
