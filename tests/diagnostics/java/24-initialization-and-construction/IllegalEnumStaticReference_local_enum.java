//! verdict: javac 25.0.5 reject h=12135eda345ae821 compiler.err.illegal.enum.static.ref@9:28 compiler.err.illegal.enum.static.ref@12:29 compiler.err.illegal.enum.static.ref@21:32
class C {
    void run() {
        enum L {
            X;
            static final int BASE = 1, LIMIT = BASE + 2, VALUE = compute();
            static final int INDIRECT = VALUE;
            int allowed = LIMIT;
            int observed = VALUE;
//~^ J24013 instance-field-initializer-reads-a-static-field
            L() {
                int other = INDIRECT;
//~^ J24013 constructor-reads-a-non-constant-final-field
            }
            static int compute() { return 1; }
        }
        class Outer {
            enum Nested {
                X;
                static final int VALUE = compute();
                int observed = VALUE;
//~^ J24013 instance-field-initializer-reads-a-static-field
                static int compute() { return 1; }
            }
        }
    }
}
