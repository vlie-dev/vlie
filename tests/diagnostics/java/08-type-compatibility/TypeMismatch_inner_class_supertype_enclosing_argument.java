//! verdict: javac 27.0.1.1 reject h=2e65dc8a767e3d03 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@18:40 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:35
class Outer<T> {
    class Inner<U> {
        U second() { return null; }
    }

    class Sub extends Inner<Long> {}

    class Echo extends Inner<T> {}

    class Box implements Comparable<T> {
        public int compareTo(T other) { return 0; }
    }
}

class Use {
    void assign(Outer<String>.Sub s, Outer<String>.Echo e, Outer<String>.Box b) {
        Outer<Object>.Inner<Long> up = s;
//                                     ^ J08001 inner-class-supertype-enclosing-argument
        Integer a = e.second();
//                  ^^^^^^^^^^ J08001 inner-class-supertype-enclosing-argument
        Comparable<Integer> cmp = b;
//                                ^ J08001 inner-class-supertype-enclosing-argument
    }
}
