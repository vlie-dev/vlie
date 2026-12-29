//! tests: J08001 method-of-qualified-inner-supertype
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3f2394fca31ff1fb
import java.util.List;

class Pair<T> {
    class Node<U> {
        U value() {
            return null;
        }

        T first() {
            return null;
        }

        List<T> all() {
            return null;
        }

        void put(T t) {}
    }
}

class Sub extends Pair<String>.Node<Integer> {
    Sub(Pair<String> p) {
        p.super();
    }
}

class Uses {
    void inherited(Sub s) {
        String a = s.first();
        Integer b = s.value();
        List<String> c = s.all();
        s.put("x");
    }

    void created(Pair<String> p) {
        Integer v = p.new Node<Integer>().value();
        String w = p.new Node<Integer>().first();
    }

    void local() {
        class Loc extends Pair<String> {}
        Loc.Node<Integer> n = new Loc().new Node<Integer>();
        String a = n.first();
        Integer b = n.value();
        n.put("y");
    }
}
