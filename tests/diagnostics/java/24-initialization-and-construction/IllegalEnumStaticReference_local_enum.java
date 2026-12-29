//! verdict: javac 27.0.1.1 reject h=546047bf78e252fc compiler.err.illegal.enum.static.ref@15:28 compiler.err.illegal.enum.static.ref@17:28 compiler.err.illegal.enum.static.ref@20:29 compiler.err.illegal.enum.static.ref@37:32
class C {
    void run() {
        interface Consts { int BASE = 10; }
        enum L {
            X;
            static final int BASE = 1, LIMIT = BASE + 2, VALUE = compute();
            static final int INDIRECT = VALUE;
            static final int QUALIFIED = L.BASE + 2;
            static final int FROM_SIBLING = Consts.BASE + 2;
            static final int NOT_CONSTANT = L.VALUE;
            int allowed = LIMIT;
            int qualified = QUALIFIED;
            int sibling = FROM_SIBLING;
            int rejected = NOT_CONSTANT;
//~^ J24013 instance-field-initializer-reads-a-static-field
            int observed = VALUE;
//~^ J24013 instance-field-initializer-reads-a-static-field
            L() {
                int other = INDIRECT;
//~^ J24013 constructor-reads-a-non-constant-final-field
            }
            static int compute() { return 1; }
        }
        class Outer {
            static final int BASE = 4;
            enum Nested {
                X;
                static final int VALUE = compute();
                static final int BASE = 3;
                static final int OWN = Nested.BASE + 2;
                static final int ENCLOSING = Outer.BASE + 2;
                static final int MEMBER = Outer.Nested.BASE + 2;
                int own = OWN;
                int enclosing = ENCLOSING;
                int member = MEMBER;
                int observed = VALUE;
//~^ J24013 instance-field-initializer-reads-a-static-field
                static int compute() { return 1; }
            }
        }
    }
}

class L {
    static int BASE;
    static final int VALUE = 1;
}
