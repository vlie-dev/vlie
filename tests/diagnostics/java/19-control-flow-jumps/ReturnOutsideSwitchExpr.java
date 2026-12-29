//! verdict: javac 27.0.1.1 reject h=f8c7ca2b8db69452 compiler.err.return.outside.switch.expression@5:21 compiler.err.return.outside.switch.expression@12:25
class Foo {
    int f(int x) {
        return switch (x) {
            case 0: return -1;
//                  ^^^^^^^^^^ J19008 return-in-switch-expression
            default: yield 0;
        };
    }
    int g(int x) {
        return switch (x) {
            case 0 -> { return -1; }
//                      ^^^^^^^^^^ J19008 return-in-switch-expression
            default -> 0;
        };
    }
}
