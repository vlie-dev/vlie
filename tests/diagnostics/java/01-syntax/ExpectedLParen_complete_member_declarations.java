//! tests: J01022 complete-member-declarations
//! expect: none
//! verdict: javac 25.0.5 accept h=92ffae983ab2ffc4
class A {
    int foo;
    void bar() {}
    <T> int baz() { return 0; }
    { int y = 1; }
}
