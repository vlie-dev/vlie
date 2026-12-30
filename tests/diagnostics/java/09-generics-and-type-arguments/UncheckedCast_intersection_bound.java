//! tests: J09012 intersection-bounded-variable
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=55b449fb5f55bea0 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@18:20 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@23:28 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@28:20 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@35:20
// A cast to a type variable whose bound is an intersection, one of whose
// types names the variable itself, from `Object`, from one of the bound's
// types, and from another variable.
interface Node {}

interface GenericNode<N> extends Node {}

interface Other {}

abstract class AbstractNode<B extends AbstractNode<B, N>, N extends Node & GenericNode<N>> {
    B parent;
    Node[] children;

    N getParent() {
        return (N) parent;
        //~^ J09012 intersection-bounded-variable
    }

    N getChild(int i) {
        return (N) children[i];
        //~^ J09012 intersection-bounded-variable
    }

    N fromObject(Object o) {
        return (N) o;
        //~^ J09012 intersection-bounded-variable
    }
}

class Methods {
    <N extends Node & Other> N plain(Node n) {
        return (N) n;
        //~^ J09012 intersection-bounded-variable
    }
}
