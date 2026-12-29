//! expect: none
//! verdict: javac 27.0.1.1 accept h=788b57f55c425076
import java.util.List;

class Probe {
    interface Supplier2<T> {
        T get();
    }

    interface Holder<B extends Supplier2<B[]>> {
        B self();
    }

    interface Node<N extends Node<N>> {
        List<N> children();
        N self();
    }

    interface Sink<S> {
        void accept(S s);
    }

    interface Contr<C extends Sink<? super C>> {
        C self();
    }

    interface Left<L extends Right<L, R>, R extends Left<L, R>> {
        L left();
        R right();
    }

    interface Right<L extends Right<L, R>, R extends Left<L, R>> {
        L left();
        R right();
    }

    static Holder<?> holder() {
        return null;
    }

    static Node<?> node() {
        return null;
    }

    static Contr<?> contr() {
        return null;
    }

    static Left<?, ?> left() {
        return null;
    }

    void array() {
        var h = holder().self();
        int n = h.get().length;
    }

    void nested() {
        var n = node().self();
        int size = n.children().size();
    }

    void contravariant() {
        var c = contr().self();
        c.toString();
    }

    void mutual() {
        var l = left().left();
        l.right().left();
    }
}
