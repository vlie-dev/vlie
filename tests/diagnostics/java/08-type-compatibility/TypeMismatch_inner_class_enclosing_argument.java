//! verdict: javac 27.0.1.1 reject h=44763ec37278d4d3 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:28
class Outer<T> {
    class Inner<U> {
        T first() { return null; }
        U second() { return null; }
    }
}

class Use {
    void parameter(Outer<String>.Inner<Integer> i) {
        Integer a = i.first();
//                  ^^^^^^^^^ J08001 inner-class-enclosing-argument
        String b = i.second();
//                 ^^^^^^^^^^ J08001 inner-class-enclosing-argument
    }
}
