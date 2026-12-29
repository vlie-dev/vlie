//! tests: J11003 reference-through-an-unread-local-class-bound
//! tests: J08010 reference-through-an-unread-local-class-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=19a3c793b61df41b
// A local class's type variable bounded by a local class, itself included,
// or by the enclosing method's type variable reaches that bound's class, so
// the second, unbound search of a reference to an instance method of it runs
// (JLS 15.13.1, 4.10.2) whatever Vlie reads of the bound.
import java.util.List;
import java.util.function.Function;

interface H<T> {
    void take(Function<T, String> f);
}

class Foo {
    String nm() {
        return "";
    }

    String nm(int width) {
        return "";
    }
}

class Shapes {
    void selfBounded() {
        class Node<N extends Node<N>> {
            List<N> kids;

            String label() {
                return "";
            }

            List<String> labels() {
                return kids.stream().map(Node::label).toList();
            }

            void take(H<N> h) {
                h.take(Node::label);
            }
        }
    }

    void siblingLocal() {
        class Loc {
            String nm() {
                return "";
            }

            String nm(int width) {
                return "";
            }
        }
        class G<T extends Loc> {
            void take(H<T> h) {
                h.take(Loc::nm);
            }

            List<String> names(List<T> items) {
                return items.stream().map(Loc::nm).toList();
            }
        }
    }

    <T extends Foo> void enclosingMethodVariable() {
        class L<U extends T> {
            void take(H<U> h) {
                h.take(Foo::nm);
            }

            List<String> names(List<U> items) {
                return items.stream().map(Foo::nm).toList();
            }
        }
    }
}
