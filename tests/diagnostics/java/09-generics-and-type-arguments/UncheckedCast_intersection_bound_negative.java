//! tests: J09012 intersection-bounded-variable-checked
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=2ac08827a3888fff
// Casts the run time checks in full: from a variable to itself, from an
// intersection-bounded variable to one of its bound's types, and to a
// bound's type from the variable.
interface Node {}

interface Other {}

class Checked<N extends Node & Other> {
    Object same(N n) {
        return (N) n;
    }

    Node toBound(N n) {
        return (Node) n;
    }

    Other toOtherBound(N n) {
        return (Other) n;
    }
}
