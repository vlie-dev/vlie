//! tests: J09016 declared-non-reifiable-element
//! xlint: unchecked
//! verdict: javac 25.0.5 accept h=9ed7fc8526e1e29e compiler.warn.unchecked.generic.array.creation@19:14 compiler.warn.unchecked.generic.array.creation@21:16 compiler.warn.unchecked.generic.array.creation@23:16 compiler.warn.unchecked.generic.array.creation@25:16
import java.util.List;

class Box<E> {
    @SuppressWarnings("unchecked")
    void add(E... es) {}
}

class Calls {
    @SuppressWarnings("unchecked")
    static void lists(List<String>... ls) {}

    @SuppressWarnings("unchecked")
    static void classes(Class<? extends Exception>... cs) {}

    void run(List<String> a, Box<List<String>> box) {
        lists(a);
        //~^ J09016 declared-non-reifiable-element
        classes(RuntimeException.class);
        //~^ J09016 declared-non-reifiable-element
        classes();
        //~^ J09016 declared-non-reifiable-element
        box.add(a);
        //~^ J09016 declared-non-reifiable-element
    }
}
