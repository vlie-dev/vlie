//! verdict: javac 27.0.1.1 reject h=7a90735e126cdd0f compiler.err.switch.expression.empty@5:16
class T {
    enum E {}
    String t(E e) {
        return switch (e) {
//             ^^^^^^ J22016 empty-switch-expression
        };
    }
}
