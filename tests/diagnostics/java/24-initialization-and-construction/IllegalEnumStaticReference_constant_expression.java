//! verdict: javac 27.0.1.1 reject h=52eb961edece8d21 compiler.err.illegal.enum.static.ref@10:17 compiler.err.illegal.enum.static.ref@12:23
enum E {
    X;
    static final int N = compute();
    static final String NAME = computeName();
    static final int LIMIT = 1 + 2;
    static final String LABEL = "a" + "b";

    E() {
        int n = N;
//~^ J24013 constructor-reads-a-non-constant-final-field
        String name = NAME;
//~^ J24013 constructor-reads-a-non-constant-final-field
        int limit = LIMIT;
        String label = LABEL;
    }

    static int compute() { return 1; }
    static String computeName() { return "name"; }
}
