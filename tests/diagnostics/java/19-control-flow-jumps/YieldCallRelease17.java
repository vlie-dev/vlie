//! release: 17
//! verdict: javac 27.0.1.1 reject h=ca81ad2611dc9e0e compiler.err.no.switch.expression.qualify@8:17
class A {
    static int yield(int x) { return x; }
    int f(int x) {
        switch (x) {
            case 0:
                yield(1);
                //~^ J19005 parenthesized-value
            default:
                return 0;
        }
    }
}
