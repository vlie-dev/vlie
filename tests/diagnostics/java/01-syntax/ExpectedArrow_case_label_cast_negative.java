//! expect: none
//! verdict: javac 27.0.1.1 accept h=d2053b7980a97acf
// A cast is a whole case label: its operand ends at the `->` of the rule and
// starts no lambda.
class A {
    static final byte C = 1;

    void f(int x) {
        switch (x) {
            case (int) C -> { return; }
            default -> { }
        }
    }
}
