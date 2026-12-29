//! tests: J09016 constructor-invocation
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=c0c898c556e2b86c compiler.warn.unchecked.generic.array.creation@12:13 compiler.warn.unchecked.generic.array.creation@24:14 compiler.warn.unchecked.generic.array.creation@31:9 compiler.warn.unchecked.generic.array.creation@33:11
import java.util.ArrayList;
import java.util.List;

class Node {
    @SuppressWarnings("unchecked")
    Node(List<String>... ls) {}

    Node(int i) {
        this(new ArrayList<String>());
        //~^ J09016 constructor-invocation
    }

    class Inner {
        @SuppressWarnings("unchecked")
        Inner(List<String>... ls) {}
    }
}

class Leaf extends Node {
    Leaf(List<String> a) {
        super(a);
        //~^ J09016 constructor-invocation
    }
}

class Calls {
    void run(List<String> a, Node n) {
        new Node(a);
        //~^ J09016 constructor-invocation
        n.new Inner(a);
        //~^ J09016 constructor-invocation
    }
}
