//! verdict: javac 27.0.1.1 reject h=311a414ef91afdce compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@13:9
import java.util.List;

// `m("s", li)` for `<T, U extends T> m(U, List<T>)`: the list makes `T`
// `Integer` and the string bounds `U` below by `String`; the two conflict only
// through the declared bound `U <: T` between the variables, which javac
// reports as `incompatible.bounds`, not as a declared bound the inferred type
// violates (JLS 18.3.1).
class Inc {
    static <T, U extends T> void m(U u, List<T> t) {}

    void use(List<Integer> li, List<Object> lo) {
        m("s", li); //~ J10002 conflict-through-a-variable-bound
        m("s", lo);
    }
}
