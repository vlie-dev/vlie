//! tests: J11004 capture-bound-takes-the-receiver-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=178ac703cb8162cd
import java.util.Collection;

abstract class IterableCheck<SELF extends IterableCheck<SELF, ACTUAL, ELEMENT>, ACTUAL extends Iterable<? extends ELEMENT>, ELEMENT> {
    abstract SELF hasSize(int size);

    @SafeVarargs
    final SELF containsExactly(ELEMENT... values) { return null; }
}

abstract class CollectionCheck<SELF extends CollectionCheck<SELF, ACTUAL, ELEMENT>, ACTUAL extends Collection<? extends ELEMENT>, ELEMENT>
        extends IterableCheck<SELF, ACTUAL, ELEMENT> {}

class Checks {
    static <E> CollectionCheck<?, Collection<? extends E>, E> check(Collection<? extends E> actual) { return null; }

    void use(Collection<String> values) {
        check(values).hasSize(2).containsExactly("A", "B");
    }
}
