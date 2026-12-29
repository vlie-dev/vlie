//! verdict: javac 27.0.1.1 reject h=903a777dcf8b4db3 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:20
class Outer<T> {
    class Inner<U> {
        void setFirst(T t) {}
    }
}

class Use {
    void call(Outer<String>.Inner<Integer> i) {
        i.setFirst(1);
//                 ^ J11003 enclosing-type-argument
    }
}
