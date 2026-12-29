//! verdict: javac 27.0.1.1 reject h=64f21ec1b241b1df compiler.err.var.might.not.have.been.initialized@6:32 compiler.err.var.might.not.have.been.initialized@15:9
class M {
    class Inner {
        void unassigned() {
            int x;
            System.out.println(x);
//                             ^ J21001 member-class-local-read-unassigned
        }
    }

    static class Nested {
        final int f;
        Nested(boolean c) {
            if (c) f = 1;
        }
//      ^ J21001 member-class-field-unassigned-at-constructor-end
    }
}
