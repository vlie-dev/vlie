//! tests: J08001 inner-class-clause-argument
//! verdict: javac 27.0.1.1 reject h=2b6ae9f78499b8d0 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:41 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:43
import java.util.ArrayList;

// Condition: a supertype clause's argument that names an inner class takes
// the enclosing type the clause's class gives it, so an element of
// `Outer<String>.Mid` is no `Outer<Integer>.Inner`.
class Outer<T> {
    class Inner {}

    class Mid extends ArrayList<Inner> {}
}

class Sub extends Outer<String> {
    class Local extends ArrayList<Inner> {}
}

class Use {
    void m(Outer<String>.Mid mid, Sub.Local local) {
        Outer<Integer>.Inner a = mid.get(0);
//                               ^^^^^^^^^^ J08001 inner-class-clause-argument
        Outer<Integer>.Inner b = local.get(0);
//                               ^^^^^^^^^^^^ J08001 inner-class-clause-argument
    }
}
