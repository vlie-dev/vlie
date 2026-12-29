//! tests: J09011 anonymous-or-local-raw-supertype
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=0cce61ab2e76e7cd compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@29:17 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@29:18 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@34:39 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@34:39 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@34:54 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@42:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@45:26
import java.util.ArrayList;
import java.util.List;
import java.util.function.Predicate;

interface Visitor<A> {
    void visit(String s, A arg);
}

class Adapter<A> implements Visitor<A> {
    public void visit(String s, A arg) {}
}

class Node {
    <A> void accept(Visitor<A> v, A arg) {}

    <T> List<T> findAll(Class<T> c, Predicate<T> p) {
        return null;
    }
}

@SuppressWarnings("rawtypes")
class Uses {
    // Condition: an anonymous class whose base type is named raw, and a
    // local class whose clause names its supertype raw.
    void run(Node n) {
        n.accept(new Adapter() {
//              ^ J09017 raw-argument
//               ^^^ J09011 anonymous-or-local-raw-supertype
            public void visit(String s, Object arg) {}
        }, null);
        List<String> found = n.findAll(String.class, new Predicate() {
//                                    ^ J09017 raw-argument
//                                    ^ J09011 erased-invocation-result
//                                                   ^^^ J09011 anonymous-or-local-raw-supertype
            public boolean test(Object o) {
                return true;
            }
        });
        Visitor<String> v = new Adapter() {};
//                          ^^^ J09011 anonymous-or-local-raw-supertype
        class Local extends ArrayList {}
        List<String> w = new Local();
//                       ^^^ J09011 anonymous-or-local-raw-supertype
    }
}
