//! tests: J11006 class-type-variable-varargs
//! expect: none
//! verdict: javac 27.0.1.1 accept h=18e7829d617f8fd8
import java.util.Collection;

abstract class ContainerTester<C, E> {
    @SafeVarargs
    protected final void expectAdded(E... elements) {}

    @SafeVarargs
    protected final void expectAdded(int index, E... elements) {}

    protected final void expectAdded(int index, Collection<E> elements) {}

    protected abstract E e0();
}

abstract class ListTester<E> extends ContainerTester<Iterable<E>, E> {}

class AddAtIndexTester<E> extends ListTester<E> {
    public void addAtIndex() {
        expectAdded(0, e0());
    }

    @Override
    protected E e0() {
        return null;
    }
}
