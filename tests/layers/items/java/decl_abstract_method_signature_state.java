@interface Ann {}

abstract class GenericAbstractMethods<T> {
    protected abstract Table<String, Integer, T> create(@Ann Object... data);

    abstract <A> GenericAbstractMethods<A> m1(A head, A... tail);

    @Ann
    abstract <A> GenericAbstractMethods<A> m2(A head, @Ann A... tail);
}

class Table<R, C, V> {}
