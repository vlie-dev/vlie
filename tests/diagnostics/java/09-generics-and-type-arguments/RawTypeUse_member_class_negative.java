//! tests: J09010 member-class-of-parameterized-type
//! expect: none
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=3295c5a853a83be3

// Condition: a member class whose enclosing type the scope supplies, or the
// name writes with arguments, isn't raw, and neither is a member class of a
// class that takes no arguments.
class Out<T> {
    class Mid {
        class In {}
    }

    static class Nest {
        class Leaf {}
    }

    void m(Mid.In a, Out<String>.Mid b, Out<T>.Mid.In c, Out.Nest d, Out.Nest.Leaf e) {}

    class Sibling {
        Mid.In inner;
    }
}

class Typed extends Out<String> {
    Mid inherited;
}
