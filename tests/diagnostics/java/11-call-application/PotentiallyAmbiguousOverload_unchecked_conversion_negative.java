//! tests: J11009 no-unchecked-conversion
//! expect: none
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=e6039ca01d62ee06
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;
import java.util.function.Function;

class Unchecked {
    void list(List<String> l, Consumer<String> c) {}
    void list(ArrayList l, Function<String, Integer> f) {}

    void map(Map<String, Integer> m, Consumer<String> c) {}
    void map(HashMap m, Function<String, Integer> f) {}

    void collection(Collection<String> c, Consumer<String> k) {}
    void collection(List l, Function<String, Integer> f) {}

    void bounded(List<? extends Number> l, Consumer<String> c) {}
    void bounded(ArrayList l, Function<String, Integer> f) {}

    void wildcardList(List<?> l, Consumer<String> c) {}
    void wildcardList(ArrayList l, Function<String, Integer> f) {}

    void wildcardCollection(Collection<?> c, Consumer<String> k) {}
    void wildcardCollection(ArrayList l, Function<String, Integer> f) {}

    void wildcardMap(Map<?, ?> m, Consumer<String> c) {}
    void wildcardMap(HashMap m, Function<String, Integer> f) {}
}

// Condition: a class whose supertype clause names a raw type has raw
// supertypes, every one above the clause included (JLS 4.8, 4.10.2).
class RawList extends ArrayList {}

class RawMap extends HashMap {}

class AboveRawList extends RawList {}

class Boxed<T> extends ArrayList {}

class RawComparable implements Comparable {
    public int compareTo(Object o) {
        return 0;
    }
}

class RawClause {
    void list(List<?> l, Consumer<String> c) {}
    void list(RawList l, Function<String, Integer> f) {}

    void map(Map<?, ?> m, Consumer<String> c) {}
    void map(RawMap m, Function<String, Integer> f) {}

    void collection(Collection<?> c, Consumer<String> k) {}
    void collection(RawList l, Function<String, Integer> f) {}

    void concrete(List<String> l, Consumer<String> c) {}
    void concrete(RawList l, Function<String, Integer> f) {}

    void direct(ArrayList<?> l, Consumer<String> c) {}
    void direct(RawList l, Function<String, Integer> f) {}

    void iterable(Iterable<?> i, Consumer<String> c) {}
    void iterable(RawList l, Function<String, Integer> f) {}

    void above(List<?> l, Consumer<String> c) {}
    void above(AboveRawList l, Function<String, Integer> f) {}

    void generic(List<?> l, Consumer<String> c) {}
    void generic(Boxed<String> b, Function<String, Integer> f) {}

    void comparable(Comparable<?> c, Consumer<String> k) {}
    void comparable(RawComparable r, Function<String, Integer> f) {}
}

// Condition: a non-static member type reached through a raw enclosing type
// is raw, and so are its supertypes (JLS 4.8).
class Outer<T> {
    class Inner implements Comparable<T> {
        public int compareTo(T o) {
            return 0;
        }
    }
}

class RawEnclosing {
    void inner(Comparable<?> c, Consumer<String> k) {}
    void inner(Outer.Inner i, Function<String, Integer> f) {}
}
