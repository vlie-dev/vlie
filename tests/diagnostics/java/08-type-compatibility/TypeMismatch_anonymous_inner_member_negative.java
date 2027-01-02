//! tests: J08001 enclosing-arguments-in-body-class-signatures-mismatch
//! verdict: javac 27.0.1.1 reject h=557b74b9ffef9076 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:31
class Store<T> {
    class Cell {
        T item;
    }

    java.util.function.Supplier<Integer> reader(Cell cell) {
        return new java.util.function.Supplier<Integer>() {
            Cell current = cell;

            public Integer get() {
                return current.item; //~ J08001
            }
        };
    }
}
