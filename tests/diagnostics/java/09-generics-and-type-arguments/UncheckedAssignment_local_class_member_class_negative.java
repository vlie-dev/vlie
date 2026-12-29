//! tests: J09011 local-class-member-class
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=a316504f584f2c5e
import java.util.List;

class Out<T> {
    class In {
        List<T> f;
    }

    class Node<U> {
        List<U> g;
    }
}

class Uses {
    void qualified() {
        class Loc extends Out<String> {}
        Loc.In i = new Loc().new In();
        List<String> a = i.f;
    }

    void body() {
        class Loc extends Out<String> {
            void q() {
                In x = new In();
                List<String> l = x.f;
            }
        }
        Out<String> o = new Out<String>() {
            void r() {
                In y = new In();
                List<String> l = y.f;
            }
        };
    }

    void created(Out<String> p) {
        Out<String>.Node<Integer> n = p.new Node<Integer>();
        List<Integer> g = p.new Node<Integer>().g;
    }
}
