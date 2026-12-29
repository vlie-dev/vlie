//! verdict: javac 27.0.1.1 reject h=4ce746977cd5e26f compiler.err.cant.apply.symbol(compiler.misc.incompatible.eq.bounds,kindname.method)@9:9
class DistinctCallerVariables {
    interface Box<T> {}
    interface Cursor<T> {}

    static <A> void same(Box<A> first, Box<A> second) {}

    <X, Y> void use(Box<Cursor<X>> first, Box<Cursor<Y>> second, Box<Cursor<X>> again) {
        same(first, second); //~ J10002 distinct-caller-variables-in-an-equality
        same(first, again);
    }
}
