//! verdict: javac 27.0.1.1 reject h=c070c7be58eeda62 compiler.err.else.without.if@4:9
class Foo {
    void f() {
        else g(1);
//~^ J01071 else-takes-its-statement
    }
    void g(int x) {}
}
