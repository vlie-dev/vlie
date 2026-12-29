//! tests: J10003 bound-of-an-enclosing-class-variable
//! verdict: javac 27.0.1.1 reject h=be594668e4ec657b compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@20:13 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@21:15
// A type parameter's bound that names an enclosing class's `K` takes the
// receiver's `String`, for the inner class's own member and for one a subclass
// inherits, so `T extends Action<K>` infers no `Action<Integer>`.
interface Action<A> {
    void run(A a);
}

class Table<K> {
    class Keys {
        <T extends Action<K>> void each(T action) {}
    }

    class Sorted extends Keys {}
}

class Use {
    void mismatched(Table<String>.Keys keys, Table<String>.Sorted sorted, Action<Integer> action) {
        keys.each(action); //~ J10003
        sorted.each(action); //~ J10003
    }

    void matched(Table<String>.Keys keys, Table<String>.Sorted sorted, Action<String> action) {
        keys.each(action);
        sorted.each(action);
    }
}
