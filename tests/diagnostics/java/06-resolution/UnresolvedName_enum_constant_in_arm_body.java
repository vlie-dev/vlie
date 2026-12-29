//! tests: J06004 enum-constant-outside-a-case-label
//! verdict: javac 27.0.1.1 reject h=7e0bc982de30b178 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@10:23 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@19:24
// Only a `case` label reads a bare name as a constant of the selector's
// enum. An arm's body is ordinary code.
class Mirror {
    enum E { A, B }

    E arrow(E e) {
        return switch (e) {
            case A -> A;
//                    ^ J06004
            default -> E.B;
        };
    }

    E group(E e) {
        switch (e) {
            case A:
                return B;
//                     ^ J06004
            default:
                return E.A;
        }
    }
}
