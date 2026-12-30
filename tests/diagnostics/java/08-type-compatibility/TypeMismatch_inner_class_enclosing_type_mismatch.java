//! verdict: javac 27.0.1.1 reject h=93a392b7944e17b8 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:42
class Outer<T> {
    class Inner<U> {}
}

class Use {
    void assign(Outer<String>.Inner<Integer> i) {
        Outer<Object>.Inner<Integer> j = i;
//                                       ^ J08001 inner-class-enclosing-type-mismatch
    }
}
