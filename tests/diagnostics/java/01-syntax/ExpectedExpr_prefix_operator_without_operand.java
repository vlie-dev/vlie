//! verdict: javac 27.0.1.1 reject h=f7b17951c94036a9 compiler.err.illegal.start.of.expr@3:16 compiler.err.illegal.start.of.expr@5:14 compiler.err.illegal.start.of.expr@7:21
class A {
    int x = (++);
//             ^ J01008 prefix-operator-without-operand
    int y = -;
//           ^ J01008 prefix-operator-without-operand
    void m() { foo(+, 1); }
//                  ^ J01008 prefix-operator-without-operand
    void foo(int a, int b) {}
}
