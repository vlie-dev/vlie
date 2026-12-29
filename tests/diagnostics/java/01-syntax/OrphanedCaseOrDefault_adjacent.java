//! verdict: javac 25.0.5 reject h=928122abe874b356 compiler.err.orphaned@4:9
class Foo {
    void f() {
        case 1: default: break;
//~^ J01076 case-and-default-in-one-run
    }
}
