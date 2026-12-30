//! tests: J09005 source-non-generic-type
//! varies: a local or anonymous-body class shadows the name later
//! verdict: javac 27.0.1.1 reject h=aad33cab7e5104c5 compiler.err.type.doesnt.take.params@10:14 compiler.err.type.doesnt.take.params@17:14
// JLS 6.3: a local class is in scope from its declaration to the end of its
// block, and a member type of an anonymous class body in that body.
class Thing {}

class Bodies {
    void local() {
        Thing<String> before;
        //~^ J09005 source-non-generic-type
        class Thing<T> {}
        Thing<String> after;
    }

    void anonymous() {
        Thing<String> outer;
        //~^ J09005 source-non-generic-type
        new Object() {
            class Thing<T> {}

            void inside() {
                Thing<String> inner;
            }
        };
    }
}
