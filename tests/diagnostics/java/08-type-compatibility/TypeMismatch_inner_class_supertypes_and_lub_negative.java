//! tests: J08001 inner-class-supertypes-and-lub
//! expect: none
//! verdict: javac 27.0.1.1 accept h=08fbfea8d2dcc5ab
import java.util.List;

class Outer<T> {
    class Inner<U> {
        T first() { return null; }
        U second() { return null; }
    }

    class Sub extends Inner<Long> {}

    class Echo extends Inner<T> {}

    class Box implements Comparable<T> {
        public int compareTo(T other) { return 0; }
    }
}

class Use {
    void supertypes(Outer<String>.Sub s, Outer<String>.Echo e, Outer<String>.Box b) {
        Outer<String>.Inner<Long> up = s;
        String a = e.second();
        Outer<String>.Inner<String> echoUp = e;
        Comparable<String> cmp = b;
        List<Outer<String>.Inner<Long>> list = List.of(s, s);
    }

    void lub(Outer<Integer>.Inner<Long> i, Outer<Long>.Inner<Long> l, boolean c) {
        Outer<? extends Number>.Inner<Long> either = c ? i : l;
        Number n = (c ? i : l).first();
        Long second = (c ? i : l).second();
    }
}
