//! verdict: javac 27.0.1.1 reject h=e473d0c7fe8537de compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:36
class Literals<T> {
    T[] toArray(Class<T> type) { return null; }

    static void use(Literals<Void> nothing) {
        Void[] empty = nothing.toArray(void.class);
        Class<Void> exact = void.class;
        Class<Integer> other = void.class;
//                             ^ J08001 void-class-literal-is-a-class-of-void
    }
}
