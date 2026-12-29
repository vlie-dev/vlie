//! verdict: javac 27.0.1.1 reject h=3d5e16cde166f96f compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:21
class Pair<T> {
    class Node<U> {
        T first() {
            return null;
        }
    }
}

class Sub extends Pair<String>.Node<Integer> {
    Sub(Pair<String> p) {
        p.super();
    }
}

class Uses {
    void inherited(Sub s) {
        var a = s.first();
        Integer n = a;
//                  ^ J08001 method-of-qualified-inner-supertype-argument
    }

    void local() {
        class Loc extends Pair<String> {}
        Loc.Node<Integer> l = new Loc().new Node<Integer>();
        var a = l.first();
        Integer n = a;
//                  ^ J08001 method-of-qualified-inner-supertype-argument
    }
}
