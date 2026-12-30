//! verdict: javac 27.0.1.1 reject h=52aeedf9300a52d8 compiler.err.expected@5:25 compiler.err.expected@6:18 compiler.err.expected@7:25
// `super` names no value. A member, a call or `::` has to follow it.
class Child {
    void use(Object x) {
        Object a = super; //~ J01015 super-without-member
        use(super); //~ J01015 super-without-member
        Object b = super + 1; //~ J01015 super-without-member
    }
}
