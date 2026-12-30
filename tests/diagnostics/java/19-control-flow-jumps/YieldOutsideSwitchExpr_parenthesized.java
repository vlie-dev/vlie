//! verdict: javac 27.0.1.1 reject h=68764419affdde7e compiler.err.no.switch.expression.qualify@5:13
class Foo {
    void f() {
        while (true) {
            yield(1 + 1);
//          ^^^^^^^^^^^^^ J19005 parenthesized-value
        }
    }
}
