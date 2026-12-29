//! tests: J01022 complete-member-declarations
//! expect: none
//! verdict: javac 27.0.1.1 accept h=92ffae983ab2ffc4
class A {
    int foo;
    void bar() {}
    <T> int baz() { return 0; }
    { int y = 1; }
}
